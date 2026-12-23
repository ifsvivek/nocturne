//! Names and folder trees as they are found in real libraries, with what they must become. `NAMES` checks one path at a time; `TREES` scans a whole folder.

use nocturne_local::{Kind, Library, Media, Parsed, naming};
use std::{fs, path::Path, sync::atomic::AtomicBool};

/// `M Title (Year)`, `E Show (Year) S01E02[-E03] | Title`, `U Title`.
fn show(p: &Parsed) -> String {
    let y = |y: &Option<u16>| y.map(|y| format!(" ({y})")).unwrap_or_default();
    match p {
        Parsed::Movie { title, year, .. } => format!("M {title}{}", y(year)),
        Parsed::Episode {
            show,
            show_year,
            season,
            episode,
            episode_end,
            title,
            ..
        } => format!(
            "E {show}{} S{season:02}E{episode:02}{}{}",
            y(show_year),
            episode_end.map(|e| format!("-E{e:02}")).unwrap_or_default(),
            title
                .as_ref()
                .map(|t| format!(" | {t}"))
                .unwrap_or_default()
        ),
        Parsed::Unmatched { title } => format!("U {title}"),
        p => format!("{p:?}"),
    }
}

#[rustfmt::skip]
const NAMES: &[(&str, &str)] = &[
    // daily shows by date
    ("Show - 2024-03-18.mkv", "E Show S2024E318"),
    ("Show 2024.03.18.mkv", "E Show S2024E318"),
    ("Show.2024.03.18.mkv", "E Show S2024E318"),
    ("Show_2024_03_18.mkv", "E Show S2024E318"),
    ("Show 2024 03 18.mkv", "E Show S2024E318"),
    ("Show - 2024-03-18 - Guest Name.mkv", "E Show S2024E318 | Guest Name"),
    ("Show - 2024-03-18 - Guest Name [1080p].mkv", "E Show S2024E318 | Guest Name"),
    ("The.Daily.Show.2024.03.18.Guest.Name.1080p.WEB.h264-GRP.mkv", "E The Daily Show S2024E318 | Guest Name"),
    ("The.Daily.Show.2024.12.05.720p.HDTV.x264-GRP.mkv", "E The Daily Show S2024E1205"),
    ("Talk Show (2015) - 2016-01-02.mkv", "E Talk Show (2015) S2016E102"),
    ("Talk Show/Talk Show - 2016-01-02.mkv", "E Talk Show S2016E102"),
    ("Talk Show (2015)/Season 2016/Talk Show - 2016-01-02.mkv", "E Talk Show (2015) S2016E102"),
    ("Talk Show/2016/Talk Show - 2016-01-02.mkv", "E Talk Show S2016E102"),
    ("Talk Show/2016/2016-01-02.mkv", "E Talk Show S2016E102"),
    ("Talk Show/Season 2016/2016-01-02 - Someone.mkv", "E Talk Show S2016E102 | Someone"),
    ("Talk Show/Specials/Talk Show - 2016-01-02 - Best Of.mkv", "E Talk Show S00E102 | Best Of"),
    ("Talk Show/Season 00/Talk Show - 2016-01-02.mkv", "E Talk Show S00E102"),
    ("Show.S2024E071.mkv", "E Show S2024E71"),
    ("Show.S2024E071.2024-03-18.mkv", "E Show S2024E71 | 2024-03-18"),
    ("Show/Season 2024/Show - S2024E05 - Name.mkv", "E Show S2024E05 | Name"),
    ("[Group] Show - 2024-03-18 [1080p].mkv", "E Show S2024E318"),
    ("Show - 2024-13-18.mkv", "M Show (2024)"),
    ("Show - 2024-03-32.mkv", "M Show (2024)"),
    ("2024-03-18.mkv", "U 2024-03-18"),
    ("Holidays/2024-03-18.mkv", "U 2024-03-18"),
    ("Movie.2019.10.bit.mkv", "M Movie (2019)"),
    // several episodes in one file
    ("Show S01E01E02.mkv", "E Show S01E01-E02"),
    ("Show S01E01-E03.mkv", "E Show S01E01-E03"),
    ("Show S01E01-03.mkv", "E Show S01E01-E03"),
    ("Show S01E01E02E03.mkv", "E Show S01E01-E03"),
    ("Show - S01E01-S01E02.mkv", "E Show S01E01-E02"),
    ("Show - S01E01+E02.mkv", "E Show S01E01-E02"),
    ("Show - S01E01 & E02 - Two.mkv", "E Show S01E01-E02 | Two"),
    ("Show.S01E01.E02.720p.mkv", "E Show S01E01-E02"),
    ("Show - s01e01-e02 - Two Parter.mkv", "E Show S01E01-E02 | Two Parter"),
    ("Show 1x01-02.mkv", "E Show S01E01-E02"),
    ("Show - 1x01-02 - Pilot.mkv", "E Show S01E01-E02 | Pilot"),
    ("Show - 1x01-1x02.mkv", "E Show S01E01-E02"),
    ("Show - 1x01x02.mkv", "E Show S01E01-E02"),
    ("Show - 1x02-720p.mkv", "E Show S01E02"),
    ("Show S01E02-720.mkv", "E Show S01E02"),
    ("Show S01E05-E04.mkv", "E Show S01E05"),
    // other spellings of season and episode
    ("Show S01.E02.mkv", "E Show S01E02"),
    ("Show S01 E02.mkv", "E Show S01E02"),
    ("Show - S01 - E02 - Name.mkv", "E Show S01E02 | Name"),
    ("Show S01EP02.mkv", "E Show S01E02"),
    ("Show Season 1 Episode 2.mkv", "E Show S01E02"),
    ("Show - Season 01 Episode 02 - Name.mkv", "E Show S01E02 | Name"),
    ("One Piece/One Piece - S01E1071.mkv", "E One Piece S01E1071"),
    ("Show s1e1.mkv", "E Show S01E01"),
    // season folders
    ("Show/Season 1/01.mkv", "E Show S01E01"),
    ("Show/Season 01/01 - Name.mkv", "E Show S01E01 | Name"),
    ("Show/Staffel 2/01 - Name.mkv", "E Show S02E01 | Name"),
    ("Show/Staffel 02/S02E01.mkv", "E Show S02E01"),
    ("Show/2. Staffel/03.mkv", "E Show S02E03"),
    ("Show/Saison 3/04.mkv", "E Show S03E04"),
    ("Show/Temporada 4/05.mkv", "E Show S04E05"),
    ("Show/Stagione 1/06.mkv", "E Show S01E06"),
    ("Show/Seizoen 1/07.mkv", "E Show S01E07"),
    ("Show/S01/08.mkv", "E Show S01E08"),
    ("Show/s2/09.mkv", "E Show S02E09"),
    ("Show/Series 2/10.mkv", "E Show S02E10"),
    ("Show/2nd Season/11.mkv", "E Show S02E11"),
    ("Show/Season 1 (2019)/12.mkv", "E Show S01E12"),
    ("Show/Season 01 [1080p]/S01E01.mkv", "E Show S01E01"),
    ("Show/Season 1 - The Start/S01E02.mkv", "E Show S01E02"),
    ("Show/Season_01/S01E03.mkv", "E Show S01E03"),
    ("Show/Season.01/S01E04.mkv", "E Show S01E04"),
    ("Show/Specials/02.mkv", "E Show S00E02"),
    ("Show/Special/03 - Making.mkv", "E Show S00E03 | Making"),
    ("Show/Season 0/04.mkv", "E Show S00E04"),
    ("Show/Season 00/Show - S00E05.mkv", "E Show S00E05"),
    ("Show Staffel 2/S02E01.mkv", "E Show S02E01"),
    ("Show Saison 2/S02E02.mkv", "E Show S02E02"),
    // years of shows
    ("Show (2019)/Season 1/Show - S01E01.mkv", "E Show (2019) S01E01"),
    ("Show (2019)/Season 1/S01E01.mkv", "E Show (2019) S01E01"),
    ("Show (2019)/Show.2019.S01E01.mkv", "E Show (2019) S01E01"),
    ("Show (2019)/Show (2021) - S02E01.mkv", "E Show (2019) S02E01"),
    ("Show 2019/Show - S01E01.mkv", "E Show (2019) S01E01"),
    ("Show [2019]/Show - S01E01.mkv", "E Show (2019) S01E01"),
    ("Show (2019) {tvdb-1234}/Season 01/Show - S01E01.mkv", "E Show (2019) S01E01"),
    // versions of a film
    ("Movie (2019) - 1080p.mkv", "M Movie (2019)"),
    ("Movie (2019) - 4K.mkv", "M Movie (2019)"),
    ("Movie (2019) - 2160p HDR.mkv", "M Movie (2019)"),
    ("Movie (2019) [2160p].mkv", "M Movie (2019)"),
    ("Movie (2019) - Theatrical.mkv", "M Movie (2019)"),
    ("Movie (2019) - Director's Cut.mkv", "M Movie (2019)"),
    ("Movie (2019) {edition-Director's Cut}.mkv", "M Movie (2019)"),
    ("Movie {edition-Final Cut} (2019).mkv", "M Movie (2019)"),
    ("Movie (2019) {edition-Final Cut} [1080p].mkv", "M Movie (2019)"),
    ("Movie (1982) - Remaster 2007.mkv", "M Movie (1982)"),
    ("Movie (1982) (2007 Remaster).mkv", "M Movie (1982)"),
    ("Movie (2019)/Movie.mkv", "M Movie (2019)"),
    ("Movie (2019)/Movie - Director's Cut.mkv", "M Movie (2019)"),
    ("Movie (2019)/Movie [Extended].mkv", "M Movie (2019)"),
    ("Movie (2019)/Movie - 4K.mkv", "M Movie (2019)"),
    ("Movie (2019)/Movie 2.mkv", "M Movie 2 (2019)"),
    ("Movie (2019)/movie - 4K.mkv", "M Movie (2019)"),
    ("Movie.2019.Theatrical.1080p.BluRay.mkv", "M Movie (2019)"),
    ("Movie.2019.EXTENDED.2160p.mkv", "M Movie (2019)"),
    // films in parts
    ("Movie (2019) - part1.mkv", "M Movie (2019)"),
    ("Movie (2019) - cd2.mkv", "M Movie (2019)"),
    ("Movie (2019)/Movie-cd1.mkv", "M Movie (2019)"),
    ("Movie (2019)/Movie part 2.mkv", "M Movie (2019)"),
    ("Movie (2019)/Movie.disc1.mkv", "M Movie (2019)"),
    ("Movie (2019)/Movie - pt2.mkv", "M Movie (2019)"),
    ("Movie (2019)/movie-cd1.mkv", "M Movie (2019)"),
    ("Movie (2019)/CD1.avi", "M Movie (2019)"),
    ("Movie.2019.CD1.DVDRip.XviD-GRP.avi", "M Movie (2019)"),
    ("Kill Bill Part 1 (2003).mkv", "M Kill Bill Part 1 (2003)"),
    ("Mockingjay Part 1 (2014)/Mockingjay Part 1.mkv", "M Mockingjay Part 1 (2014)"),
    ("Dune Part Two (2024)/Dune Part Two (2024).mkv", "M Dune Part Two (2024)"),
    // titles that look like something else
    ("1917 (2019).mkv", "M 1917 (2019)"),
    ("1917 (2019)/1917 (2019) 1080p.mkv", "M 1917 (2019)"),
    ("2001 A Space Odyssey (1968).mkv", "M 2001 A Space Odyssey (1968)"),
    ("Wonder Woman 1984 (2020).mkv", "M Wonder Woman 1984 (2020)"),
    ("Wonder.Woman.1984.2020.1080p.mkv", "M Wonder Woman 1984 (2020)"),
    ("Se7en.1995.mkv", "M Se7en (1995)"),
    ("The Interview (2014).mkv", "M The Interview (2014)"),
    ("The Big Short (2015).mkv", "M The Big Short (2015)"),
    ("Trailer Park Boys/Season 1/Trailer Park Boys - S01E01.mkv", "E Trailer Park Boys S01E01"),
    ("300 (2006).mkv", "M 300 (2006)"),
    ("9 (2009).mkv", "M 9 (2009)"),
    ("Ocean's Eleven (2001).mkv", "M Ocean's Eleven (2001)"),
    ("Movies/Alien (1979)/Alien (1979).mkv", "M Alien (1979)"),
    ("Movies/A/Alien (1979)/Alien.mkv", "M Alien (1979)"),
    ("Alien Collection/Alien (1979)/Alien (1979).mkv", "M Alien (1979)"),
    ("24/Season 1/24 - S01E01.mkv", "E 24 S01E01"),
    ("The 100/Season 1/The 100 - S01E01.mkv", "E The 100 S01E01"),
    ("9-1-1/Season 1/9-1-1 - S01E02.mkv", "E 9-1-1 S01E02"),
    ("1923/Season 1/1923 - S01E01.mkv", "E 1923 S01E01"),
];

#[test]
fn names() {
    let bad: Vec<String> = NAMES
        .iter()
        .filter_map(|(p, want)| {
            let got = show(&naming::parse(Path::new(p), Media::Video));
            (got != *want).then(|| format!("{p}\n   want {want}\n   got  {got}"))
        })
        .collect();
    assert!(bad.is_empty(), "{} wrong:\n{}", bad.len(), bad.join("\n"));
}

/// Files (`path` or `path=content`), and the library they make: `M film (year) [versions, best first] xparts <collection>`, `S show (year): episodes`, `X kind of a title`, `U unmatched`, `T track`; sorted.
#[rustfmt::skip]
const TREES: &[(&[&str], &[&str])] = &[
    // --- versions
    (&["Movie (2019)/Movie (2019) - 1080p.mkv", "Movie (2019)/Movie (2019) - 4K.mkv"], &["M Movie (2019) [4K, 1080p]"]),
    (&["Movie (2019) - 1080p.mkv", "Movie (2019) - 2160p.mkv"], &["M Movie (2019) [2160p, 1080p]"]),
    (&["Movie (2019)/Movie (2019).mkv", "Movie (2019)/Movie (2019) [2160p].mkv"], &["M Movie (2019) [2160p, -]"]),
    (&["Movie (2019)/Movie (2019) {edition-Director's Cut} - 1080p.mkv", "Movie (2019)/Movie (2019) - 720p.mkv"], &["M Movie (2019) [Director's Cut 1080p, 720p]"]),
    (&["Movie (2019)/Movie (2019) - Theatrical 1080p.mkv", "Movie (2019)/Movie (2019) - Extended 720p.mkv"], &["M Movie (2019) [Theatrical 1080p, Extended 720p]"]),
    (&["Movie (2019)/Movie - 720p.mkv", "Movie (2019)/Movie - 1080p.mkv", "Movie (2019)/Movie - 480p.mkv"], &["M Movie (2019) [1080p, 720p, 480p]"]),
    (&["Movie.2019.1080p.BluRay.x264-A.mkv", "Movie.2019.720p.WEB-DL.x264-B.mkv"], &["M Movie (2019) [1080p BluRay x264-A, 720p WEB-DL x264-B]"]),
    (&["Movie (2019)/Movie (2019).mkv", "Movie (1988)/Movie (1988).mkv"], &["M Movie (1988)", "M Movie (2019)"]),
    (&["a/Heat (1995).mkv", "b/Heat (1995).mkv"], &["M Heat (1995)", "M Heat (1995)"]),
    (&["Alien (1979).mkv", "Aliens (1986).mkv", "Alien 3 (1992).mkv"], &["M Alien (1979)", "M Alien 3 (1992)", "M Aliens (1986)"]),
    (&["Movie (2019)/Movie (2019) - 1080p.mkv", "Movie (2019)/Movie (2019) - 4K.mkv", "Movie (2019)/movie.nfo=<movie><title>Real Name</title></movie>"], &["M Real Name (2019) [4K, 1080p]"]),
    (&["Show/Show - S01E01 - 720p.mkv", "Show/Show - S01E01 - 1080p.mkv", "Show/Show - S01E02.mkv"], &["S Show: S01E01[1080p, 720p] S01E02"]),
    (&["Show/Season 1/Show - S01E01.mkv", "Other Copy/Show - S01E01 [2160p].mkv"], &["S Show: S01E01[2160p, -]"]),
    (&["Show/Show - S01E01-E02.mkv", "Show/Show - S01E01.mkv"], &["S Show: S01E01 S01E01-E02"]),
    // --- parts
    (&["Movie (2019) - part1.mkv", "Movie (2019) - part2.mkv"], &["M Movie (2019) x2"]),
    (&["Movie (2019)/Movie (2019) cd1.avi", "Movie (2019)/Movie (2019) cd2.avi", "Movie (2019)/Movie (2019) cd3.avi"], &["M Movie (2019) x3"]),
    (&["Movie (2019)/Movie-disc1.mkv", "Movie (2019)/Movie-disc2.mkv"], &["M Movie (2019) x2"]),
    (&["Movie (2019)/cd1.avi", "Movie (2019)/cd2.avi"], &["M Movie (2019) x2"]),
    (&["Movie (2019)/Movie (2019) - pt1.mkv", "Movie (2019)/Movie (2019) - pt2.mkv", "Movie (2019)/Movie (2019) - 2160p.mkv"], &["M Movie (2019) [2160p, -]"]),
    (&["Movie (2019)/Movie (2019) - 1080p - part1.mkv", "Movie (2019)/Movie (2019) - 1080p - part2.mkv", "Movie (2019)/Movie (2019) - 480p.mkv"], &["M Movie (2019) [1080p, 480p] x2"]),
    (&["Movie (2019) - part2.mkv"], &["M Movie (2019)"]),
    (&["Kill Bill Part 1 (2003).mkv", "Kill Bill Part 2 (2004).mkv"], &["M Kill Bill Part 1 (2003)", "M Kill Bill Part 2 (2004)"]),
    (&["Dune Part 2 (2024)/Dune Part 2 (2024) - 1080p.mkv", "Dune Part 2 (2024)/Dune Part 2 (2024) - 4K.mkv"], &["M Dune Part 2 (2024) [4K, 1080p]"]),
    (&["Movie.2010.DVD5.mkv", "Movie.2010.DVD9.mkv=the larger of the two files"], &["M Movie (2010) [DVD9, DVD5]"]),
    (&["Show/Show - S01E01 - part1.mkv", "Show/Show - S01E01 - part2.mkv"], &["S Show: S01E01x2"]),
    // --- extras
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Extras/Clip.mkv"], &["M Heat (1995)", "X Unknown of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Featurettes/Making Of.mkv"], &["M Heat (1995)", "X Featurette of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Behind The Scenes/A.mkv"], &["M Heat (1995)", "X BehindTheScenes of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Deleted Scenes/A (2001).mkv"], &["M Heat (1995)", "X DeletedScene of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Interviews/A.mkv"], &["M Heat (1995)", "X Interview of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Scenes/A.mkv", "Heat (1995)/Shorts/B.mkv"], &["M Heat (1995)", "X Scene of Heat", "X Short of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Trailers/A.mkv", "Heat (1995)/Other/B.mkv"], &["M Heat (1995)", "X Trailer of Heat", "X Unknown of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Extras/Disc 2/Clip.mkv"], &["M Heat (1995)", "X Unknown of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Heat (1995)-trailer.mkv"], &["M Heat (1995)", "X Trailer of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/trailer.mp4"], &["M Heat (1995)", "X Trailer of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Heat (1995) - Trailer.mkv"], &["M Heat (1995)", "X Trailer of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/On set-behindthescenes.mkv", "Heat (1995)/Pacino-interview.mkv"], &["M Heat (1995)", "X BehindTheScenes of Heat", "X Interview of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/A-featurette.mkv", "Heat (1995)/B-deleted.mkv", "Heat (1995)/C-scene.mkv", "Heat (1995)/D-short.mkv"], &["M Heat (1995)", "X DeletedScene of Heat", "X Featurette of Heat", "X Scene of Heat", "X Short of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/Heat (1995)-sample.mkv", "Heat (1995)/sample.mkv", "Heat (1995)/Sample/heat.mkv"], &["M Heat (1995)"]),
    (&["Heat (1995).mkv", "Heat (1995)-trailer.mkv", "Alien (1979).mkv"], &["M Alien (1979)", "M Heat (1995)", "X Trailer of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/theme.mp3", "Heat (1995)/backdrops/loop.mp4"], &["M Heat (1995)", "X ThemeSong of Heat", "X ThemeVideo of Heat"]),
    (&["Heat (1995)/Heat (1995).mkv", "Heat (1995)/theme-music/a.mp3"], &["M Heat (1995)", "X ThemeSong of Heat"]),
    (&["Heat (1995)/Heat (1995) - 4K.mkv", "Heat (1995)/Heat (1995) - 1080p.mkv", "Heat (1995)/Extras/A.mkv"], &["M Heat (1995) [4K, 1080p]", "X Unknown of Heat"]),
    (&["Show/Season 1/Show - S01E01.mkv", "Show/Extras/A.mkv", "Show/theme.mp3"], &["S Show: S01E01", "X ThemeSong of Show", "X Unknown of Show"]),
    (&["Show/Season 1/Show - S01E01.mkv", "Show/Season 1/Extras/Show - S01E99.mkv"], &["S Show: S01E01", "X Unknown of Show"]),
    (&["Show/Season 1/Show - S01E01.mkv", "Show/Season 1/Show - S01E01-deleted.mkv"], &["S Show: S01E01", "X DeletedScene of Episode 1"]),
    (&["Show/Season 1/Show - S01E01.mkv", "Show/Show-trailer.mkv"], &["S Show: S01E01", "X Trailer of Show"]),
    (&["Shorts/Piper (2016).mkv", "Other/Clip (2010).mkv"], &["M Clip (2010)", "M Piper (2016)"]),
    (&["Trailers/New Film (2027).mkv"], &[]),
    (&["The Big-Short.mkv"], &["U The Big-Short"]),
    (&["Band/Album/theme.mp3", "Band/Album/02 Song.mp3"], &["T Song", "T theme"]),
    // --- folder names
    (&["Show/Staffel 1/Show - S01E01.mkv", "Show/Staffel 2/01 - Zwei.mkv", "Show/Specials/Show - S00E01.mkv"], &["S Show: S00E01 S01E01 S02E01"]),
    (&["Show/Saison 1/01.mkv", "Show/Temporada 2/01.mkv", "Show/S03/01.mkv"], &["S Show: S01E01 S02E01 S03E01"]),
    (&["Daily/2023/Daily - 2023-12-31.mkv", "Daily/2024/Daily - 2024-01-02.mkv", "Daily/2024/Daily - 2024-01-01.mkv", "Daily/tvshow.nfo=<tvshow><title>The Daily</title></tvshow>"], &["S The Daily: S2023E1231 S2024E101 S2024E102"]),
    (&["Daily.2024.03.18.720p.mkv", "Daily.2024.03.18.1080p.mkv", "Daily.2024.03.19.mkv"], &["S Daily: S2024E318[1080p, 720p] S2024E319"]),
    (&["My Show/tvshow.nfo=<tvshow><title>Proper Name</title></tvshow>", "My Show/MyShw - S01E01.mkv", "My Show/M.S. - S01E02.mkv"], &["S Proper Name: S01E01 S01E02"]),
    (&["Show/tvshow.nfo=<tvshow><title>Proper Name</title></tvshow>", "Show/Season 1/Show - S01E01.mkv"], &["S Proper Name: S01E01"]),
    // --- shows of one name
    (&["Show (2005)/Season 1/Show - S01E01.mkv", "Show (2019)/Season 1/Show - S01E01.mkv"], &["S Show (2005): S01E01", "S Show (2019): S01E01"]),
    (&["Show (2019)/Season 1/Show - S01E01.mkv", "Show/Season 1/Show - S01E02.mkv"], &["S Show (2019): S01E01 S01E02"]),
    (&["Show/tvshow.nfo=<tvshow><title>Show</title><year>2001</year></tvshow>", "Show/Show - S01E01.mkv", "Show (2019)/Show (2019) - S01E01.mkv"], &["S Show (2001): S01E01", "S Show (2019): S01E01"]),
    (&["Show (2020)/Season 1/Show - S01E01.mkv", "Show Season 2 (2022)/Show - S02E01.mkv"], &["S Show (2020): S01E01 S02E01"]),
    // --- collections
    (&["Alien Collection/Alien (1979)/Alien (1979).mkv", "Alien Collection/Aliens (1986)/Aliens (1986).mkv"], &["M Alien (1979) <Alien Collection>", "M Aliens (1986) <Alien Collection>"]),
    (&["Alien Collection/Alien (1979).mkv", "Alien Collection/Aliens (1986).mkv"], &["M Alien (1979) <Alien Collection>", "M Aliens (1986) <Alien Collection>"]),
    (&["Bond/collection.nfo=<collection><title>James Bond</title></collection>", "Bond/Dr. No (1962)/Dr. No (1962).mkv", "Bond/Goldfinger (1964)/Goldfinger (1964).mkv"], &["M Dr. No (1962) <James Bond>", "M Goldfinger (1964) <James Bond>"]),
    (&["Bond/set.nfo=<set><name>James Bond</name></set>", "Bond/Dr. No (1962)/Dr. No (1962).mkv"], &["M Dr. No (1962) <James Bond>"]),
    (&["Movie Collection/Alien (1979)/Alien (1979).mkv", "Movie Collection/Heat (1995)/Heat (1995).mkv"], &["M Alien (1979)", "M Heat (1995)"]),
    (&["Alien Collection/Alien (1979)/Alien (1979).mkv"], &["M Alien (1979)"]),
    (&["Alien Collection/Alien (1979)/movie.nfo=<movie><set><name>Mine</name></set></movie>", "Alien Collection/Alien (1979)/Alien (1979).mkv", "Alien Collection/Aliens (1986)/Aliens (1986).mkv"], &["M Alien (1979) <Mine>", "M Aliens (1986) <Alien Collection>"]),
    // --- ignored
    (&["Heat (1995).mkv", "@eaDir/Heat (1995).mkv", "#recycle/Old (1990).mkv", ".Trash-1000/Gone (1991).mkv", "lost+found/x (1992).mkv", "$RECYCLE.BIN/y (1993).mkv"], &["M Heat (1995)"]),
    (&["Heat (1995).mkv", "Private/.nocturneignore=", "Private/Deep/A (2000).mkv"], &["M Heat (1995)"]),
    (&["Heat (1995).mkv", "Private/.ignore=", "Private/A (2000).mkv", "Phone/.nomedia=", "Phone/B (2001).mkv"], &["M Heat (1995)"]),
    (&["Heat (1995).mkv", "Thumbs.db", "New (2001).mkv.part", "desktop.ini"], &["M Heat (1995)"]),
];

fn library(files: &[&str]) -> (tempfile::TempDir, Library) {
    let t = tempfile::tempdir().unwrap();
    let media = t.path().join("media");
    fs::create_dir(&media).unwrap();
    for f in files {
        let (rel, text) = f.split_once('=').unwrap_or((f, f));
        let p = media.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    let mut lib = Library::open(t.path().join("data")).unwrap();
    let scan = |lib: &mut Library| {
        lib.scan(
            std::slice::from_ref(&media),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap()
    };
    let first = scan(&mut lib);
    assert!(first.warnings.is_empty(), "{:?}", first.warnings);
    // A second scan of the same tree changes nothing.
    let again = scan(&mut lib);
    assert_eq!(
        (again.added, again.updated, again.moved, again.missing),
        (0, 0, 0, 0),
        "{files:?}"
    );
    (t, lib)
}

fn summary(lib: &Library) -> Vec<String> {
    let versions = |id| {
        let v = lib.versions(id);
        let mut s = String::new();
        if v.len() > 1 {
            let n: Vec<_> = v.iter().map(|v| v.name.as_deref().unwrap_or("-")).collect();
            s = format!("[{}]", n.join(", "));
        }
        let parts = v.first().map_or(1, |v| v.parts.len());
        (s, parts)
    };
    let mut out = vec![];
    for v in lib.items(Kind::Movie) {
        let (names, parts) = versions(v.id);
        let set = lib.nfo(v.id).and_then(|m| m.collection.clone());
        let mut s = format!("M {}", v.title);
        s += &v.year.map(|y| format!(" ({y})")).unwrap_or_default();
        if !names.is_empty() {
            s += &format!(" {names}");
        }
        if parts > 1 {
            s += &format!(" x{parts}");
        }
        s += &set.map(|c| format!(" <{}>", c.name)).unwrap_or_default();
        out.push(s);
        for x in lib.extras(v.id) {
            out.push(format!("X {} of {}", x.kind.as_str(), v.title));
        }
    }
    for s in lib.series() {
        let mut eps = vec![];
        for n in &s.seasons {
            for v in lib.episodes(&s.show, *n) {
                let (names, parts) = versions(v.id);
                let mut e = format!("S{n:02}E{:02}", v.episode.unwrap());
                e += &v
                    .episode_end
                    .map(|e| format!("-E{e:02}"))
                    .unwrap_or_default();
                e += &names;
                if parts > 1 {
                    e += &format!("x{parts}");
                }
                eps.push(e);
                for x in lib.extras(v.id) {
                    out.push(format!("X {} of {}", x.kind.as_str(), v.title));
                }
            }
        }
        out.push(format!(
            "S {}{}: {}",
            s.name,
            s.year.map(|y| format!(" ({y})")).unwrap_or_default(),
            eps.join(" ")
        ));
        for x in lib.series_extras(&s.show) {
            out.push(format!("X {} of {}", x.kind.as_str(), s.name));
        }
    }
    out.extend(
        lib.items(Kind::Unmatched)
            .iter()
            .map(|v| format!("U {}", v.title)),
    );
    out.extend(
        lib.items(Kind::Track)
            .iter()
            .map(|v| format!("T {}", v.title)),
    );
    out.sort();
    out
}

#[test]
fn trees() {
    assert!(
        NAMES.len() + TREES.len() >= 200,
        "{}",
        NAMES.len() + TREES.len()
    );
    let bad: Vec<String> = TREES
        .iter()
        .filter_map(|(files, want)| {
            let (_t, lib) = library(files);
            let got = summary(&lib);
            // The folder `Show (2019)` and a loose `Show` are one show; which of the two spellings names it depends on the order the
            // file system lists the folders in (hash order on ext4, name order on APFS): either is right.
            let either =
                *want == ["S Show (2019): S01E01 S01E02"] && got == ["S Show: S01E01 S01E02"];
            (got != *want && !either)
                .then(|| format!("{files:#?}\n   want {want:?}\n   got  {got:?}"))
        })
        .collect();
    assert!(bad.is_empty(), "{} wrong:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn versions_keep_the_folder_art_and_share_the_watched_state() {
    let (_t, mut lib) = library(&[
        "Heat (1995)/Heat (1995) - 1080p.mkv",
        "Heat (1995)/Heat (1995) - 4K.mkv",
        "Heat (1995)/Heat (1995)-trailer.mkv",
        "Heat (1995)/poster.jpg",
        "Heat (1995)/banner.jpg",
        "Heat (1995)/clearart.png",
        "Heat (1995)/clearlogo.png",
        "Heat (1995)/landscape.jpg",
        "Heat (1995)/disc.png",
        "Heat (1995)/Heat (1995) - 4K-thumb.jpg",
    ]);
    let v = lib.items(Kind::Movie).remove(0);
    let name = |p: &Option<std::path::PathBuf>| {
        p.as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let a = &v.art;
    assert_eq!(
        [
            &a.poster,
            &a.banner,
            &a.clearart,
            &a.logo,
            &a.landscape,
            &a.disc,
            &a.thumb
        ]
        .map(name),
        [
            "poster.jpg",
            "banner.jpg",
            "clearart.png",
            "clearlogo.png",
            "landscape.jpg",
            "disc.png",
            "Heat (1995) - 4K-thumb.jpg"
        ]
    );
    assert_eq!(a.wide(), a.thumb.as_ref());
    let all = lib.versions(v.id);
    assert_eq!(all[0].id, v.id);
    lib.set_progress(all[1].id, 90).unwrap();
    assert_eq!(lib.state(v.id).resume_secs, 90);
    assert_eq!(lib.continue_watching(5).len(), 1, "one title, listed once");
    // Asked for by the lesser version (an old link), that one comes first.
    assert_eq!(lib.versions(all[1].id)[0].id, all[1].id);
    // An extra plays by its own id but is found by no list or search.
    let x = lib.extras(v.id).remove(0);
    assert!(lib.resolve_path(x.view.id).is_ok());
    assert!(lib.search("trailer").is_empty());
    assert_eq!(lib.libraries()[0].items, 1);
}

#[test]
fn a_dated_episode_has_its_air_date() {
    let (_t, lib) = library(&["Daily/Daily - 2024-03-18.mkv"]);
    let v = lib.episodes("Daily", 2024).remove(0);
    assert_eq!(v.aired.as_deref(), Some("2024-03-18"));
    assert_eq!(v.title, "2024-03-18");
    assert!(
        lib.online_targets(1).iter().all(|t| t.episode.is_none()),
        "never looked up by a number that is not the provider's"
    );
}

#[test]
fn a_trailer_becomes_an_extra_and_a_new_one_changes_the_signature() {
    let (t, mut lib) = library(&["Heat (1995)/Heat (1995)-short.mkv"]);
    let media = t.path().join("media");
    assert_eq!(lib.items(Kind::Movie).len(), 1, "alone it is a film");
    fs::write(media.join("Heat (1995)/Heat (1995).mkv"), "film").unwrap();
    lib.scan(
        std::slice::from_ref(&media),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    assert_eq!(summary(&lib), ["M Heat (1995)", "X Short of Heat"]);
    fs::create_dir(media.join("Heat (1995)/Extras")).unwrap();
    let before = nocturne_local::tree_signature(&media).unwrap();
    fs::write(media.join("Heat (1995)/Extras/New.mkv"), "x").unwrap();
    assert_ne!(before, nocturne_local::tree_signature(&media).unwrap());
}
