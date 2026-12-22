//! Subtitles for clients that play files directly (docs/dev/GATEWAY_PLAN.md section 14): nothing is burned in.
//!
//! * Text subtitles (embedded, or files next to the video) are delivered as files (`DeliveryMethod` `External`) through `/Videos/{id}/{msid}/Subtitles/{index}[/{ticks}]/Stream.{srt|vtt|ass}`. SRT and WebVTT files are converted here; embedded streams and the other text formats by the system ffmpeg.
//! * Bitmap subtitles (PGS, VobSub, DVB) stay in the video (`Embed`): a player with its own decoder shows them, for any other the track's title says that the device does not support it.
use crate::idmap::Gid;
use crate::transcode::{embeds, file_arg, resolve, sub_profile, tools};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use nocturne_core::source::SourceId;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const TIMEOUT: Duration = Duration::from_secs(120);
/// A larger subtitle file is not text anybody reads.
const MAX_FILE: u64 = 16 << 20;
/// Put behind the title of a track that this client can neither get as a file nor decode from the video.
pub const UNSUPPORTED: &str = "Not supported on this device";
/// Put behind the title of a bitmap track that the client decodes from the video itself.
pub const EMBEDDED_ONLY: &str = "Embedded only";

/// Whether `codec` (ffprobe's or Jellyfin's name) is a text format, which can be delivered as a file.
pub fn is_text(codec: &str) -> bool {
    matches!(
        codec.to_ascii_lowercase().as_str(),
        "subrip"
            | "srt"
            | "ass"
            | "ssa"
            | "webvtt"
            | "vtt"
            | "mov_text"
            | "text"
            | "microdvd"
            | "subviewer"
    )
}

// ---------------------------------------------------------------- files next to the video

/// What the name of a subtitle file says (`Movie.en.forced.srt`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Name {
    pub language: Option<String>,
    pub forced: bool,
    pub default: bool,
    pub hearing_impaired: bool,
    /// Lower-case extension.
    pub ext: String,
}

/// The parts of `file` after the video's `stem`; `None` when it is not a subtitle file of that video.
pub fn parse_name(stem: &str, file: &str) -> Option<Name> {
    let (rest, ext) = file.strip_prefix(stem)?.rsplit_once('.')?;
    let ext = ext.to_ascii_lowercase();
    if !matches!(ext.as_str(), "srt" | "ass" | "ssa" | "vtt" | "sub") {
        return None;
    }
    let mut n = Name {
        ext,
        ..Default::default()
    };
    if rest.is_empty() {
        return Some(n);
    }
    for t in rest.strip_prefix('.')?.split('.') {
        match t.to_ascii_lowercase().as_str() {
            "forced" | "foreign" => n.forced = true,
            "default" => n.default = true,
            "sdh" | "cc" => n.hearing_impaired = true,
            // Hindi, unless a language came first (`Movie.en.hi.srt`).
            "hi" if n.language.is_some() => n.hearing_impaired = true,
            l if n.language.is_none() => n.language = language(l),
            _ => {}
        }
    }
    Some(n)
}

/// A language from a lower-case name part: `en`, `eng`, `pt-br`, `english`.
fn language(t: &str) -> Option<String> {
    let code = |c: &str| (2..=3).contains(&c.len()) && c.chars().all(|c| c.is_ascii_alphabetic());
    let (base, region) = t.split_once(['-', '_']).unwrap_or((t, ""));
    if code(base) && (region.is_empty() || region.chars().all(|c| c.is_ascii_alphanumeric())) {
        return Some(t.replace('_', "-"));
    }
    nocturne_core::video::LANGUAGES
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(t))
        .map(|(_, codes)| codes[0].to_string())
}

/// The codec of a subtitle file. `.sub` is MicroDVD or SubViewer text, or the bitmaps of a VobSub pair.
pub fn file_codec(p: &Path, ext: &str) -> &'static str {
    match ext {
        "srt" => "subrip",
        "ass" => "ass",
        "ssa" => "ssa",
        "vtt" => "webvtt",
        _ => {
            use std::io::Read;
            let mut head = vec![];
            if let Ok(f) = std::fs::File::open(p) {
                let _ = f.take(512).read_to_end(&mut head);
            }
            let text = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&head);
            if text.is_empty() || text.contains(&0) {
                "dvd_subtitle"
            } else if text.starts_with(b"{") {
                "microdvd"
            } else {
                "subviewer"
            }
        }
    }
}

/// Subtitle files next to `media`, only from its own directory (a symlink out of it is ignored).
pub fn sidecars(media: &Path) -> Vec<(PathBuf, Name)> {
    let (Some(dir), Some(stem)) = (media.parent(), media.file_stem().and_then(|s| s.to_str()))
    else {
        return vec![];
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let canon_dir = std::fs::canonicalize(dir).ok();
    let mut out: Vec<(PathBuf, Name)> = rd
        .flatten()
        .filter_map(|e| {
            let n = parse_name(stem, e.file_name().to_str()?)?;
            let p = e.path();
            let real = std::fs::canonicalize(&p).ok()?;
            (real.parent() == canon_dir.as_deref()).then_some((p, n))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

// ---------------------------------------------------------------- PlaybackInfo

/// The format a text subtitle is served in: its own when the client takes that format as a file, else WebVTT.
pub fn format_for(p: &Value, codec: &str) -> &'static str {
    match codec {
        "ass" if sub_profile(p, "ass", "External") => "ass",
        "ssa" if sub_profile(p, "ssa", "External") => "ssa",
        "subrip" | "srt"
            if !sub_profile(p, "vtt", "External") && sub_profile(p, "srt", "External") =>
        {
            "srt"
        }
        _ => "vtt",
    }
}

/// How each subtitle of a direct-played media source (already rewritten to gateway ids) reaches the client with `profile`. `extract`: embedded text can be read out of the video (always by a Jellyfin server; here it needs ffmpeg).
pub fn deliver(src: &mut Value, item: Gid, token: Option<&str>, profile: &Value, extract: bool) {
    let msid = src["Id"].as_str().unwrap_or("").to_string();
    for s in src["MediaStreams"].as_array_mut().into_iter().flatten() {
        if s["Type"] != "Subtitle" {
            continue;
        }
        let codec = s["Codec"].as_str().unwrap_or("").to_ascii_lowercase();
        let external = s["IsExternal"] == true;
        let text = s["IsTextSubtitleStream"] == true || is_text(&codec);
        let as_file = text && (external || extract);
        s["IsTextSubtitleStream"] = text.into();
        s["SupportsExternalStream"] = as_file.into();
        if as_file {
            s["DeliveryMethod"] = "External".into();
            s["IsExternalUrl"] = false.into();
            s["DeliveryUrl"] = format!(
                "/Videos/{item}/{msid}/Subtitles/{}/0/Stream.{}{}",
                s["Index"],
                format_for(profile, &codec),
                token.map(|t| format!("?ApiKey={t}")).unwrap_or_default()
            )
            .into();
            continue;
        }
        s["DeliveryMethod"] = "Embed".into();
        if let Some(o) = s.as_object_mut() {
            o.remove("DeliveryUrl");
            o.remove("IsExternalUrl");
        }
        // A bitmap file next to the video is not in the video either.
        let shown = !external && embeds(profile, &codec);
        let note = if shown { EMBEDDED_ONLY } else { UNSUPPORTED };
        let title = s["DisplayTitle"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map_or_else(|| codec.to_ascii_uppercase(), String::from);
        s["DisplayTitle"] = format!("{title} ({note})").into();
    }
}

// ---------------------------------------------------------------- SRT and WebVTT

/// Start and end in milliseconds, and the text.
type Cue = (u64, u64, String);

/// Subtitle text of unknown encoding: UTF-8, UTF-16 with a byte order mark, else Latin-1.
fn decode(b: &[u8]) -> String {
    let utf16 = |b: &[u8], f: fn([u8; 2]) -> u16| {
        let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|c| f(*c)).collect();
        String::from_utf16_lossy(&u)
    };
    match b {
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => {
            let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b);
            std::str::from_utf8(b)
                .map_or_else(|_| b.iter().map(|c| char::from(*c)).collect(), String::from)
        }
    }
}

/// `[hh:]mm:ss,mmm` or `[hh:]mm:ss.mmm` in milliseconds.
fn millis(t: &str) -> Option<u64> {
    let (hms, ms) = t.trim().split_once([',', '.'])?;
    let secs = hms.split(':').try_fold(0u64, |a, p| {
        a.checked_mul(60)?.checked_add(p.trim().parse().ok()?)
    })?;
    // `1,5` is half a second, not 5 ms.
    let ms: String = ms.chars().chain("000".chars()).take(3).collect();
    secs.checked_mul(1000)?.checked_add(ms.parse().ok()?)
}

/// The cues of an SRT or WebVTT file; whatever is not a cue (numbers, headers, `NOTE`, `STYLE`) is dropped, and so are WebVTT cue settings.
fn cues(text: &str) -> Vec<Cue> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = text.lines();
    let mut out = vec![];
    while let Some(l) = lines.next() {
        let Some((a, b)) = l.split_once("-->") else {
            continue;
        };
        let end = b.split_whitespace().next().unwrap_or("");
        let (Some(a), Some(b)) = (millis(a), millis(end)) else {
            continue;
        };
        let body: Vec<&str> = lines
            .by_ref()
            .take_while(|l| !l.trim().is_empty())
            .collect();
        out.push((a, b, body.join("\n")));
    }
    out
}

fn stamp(ms: u64, sep: char) -> String {
    let s = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}{sep}{:03}",
        s / 3600,
        s / 60 % 60,
        s % 60,
        ms % 1000
    )
}

/// An SRT or WebVTT file as WebVTT (`vtt`) or SRT.
pub fn convert(text: &str, vtt: bool) -> String {
    let sep = if vtt { '.' } else { ',' };
    let mut out = String::from(if vtt { "WEBVTT\n\n" } else { "" });
    for (i, (a, b, body)) in cues(text).iter().enumerate() {
        if !vtt {
            out.push_str(&format!("{}\n", i + 1));
        }
        out.push_str(&format!(
            "{} --> {}\n{body}\n\n",
            stamp(*a, sep),
            stamp(*b, sep)
        ));
    }
    out
}

/// WebVTT cues as Jellyfin's subtitle track events (`Id`, `Text` with `\n` line breaks, start and end in ticks).
fn track_events(vtt: &str) -> Vec<Value> {
    cues(vtt)
        .into_iter()
        .enumerate()
        .map(|(i, (a, b, text))| {
            json!({
                "Id": (i + 1).to_string(),
                "Text": text,
                "StartPositionTicks": a * 10_000,
                "EndPositionTicks": b * 10_000,
            })
        })
        .collect()
}

// ---------------------------------------------------------------- the route

fn err(code: StatusCode, msg: &'static str) -> Response {
    (code, msg).into_response()
}

/// A text subtitle of a local file as `vtt`, `srt`, `ass`/`ssa` or `js`: a file in that format as it is, SRT and WebVTT files converted here, anything else by ffmpeg once and kept in the cache.
pub async fn serve(
    st: &crate::state::State,
    src: SourceId,
    member: &str,
    index: u32,
    fmt: &str,
) -> Response {
    if fmt == "js" {
        // jellyfin-web's own subtitle renderer asks for `Stream.js`: the WebVTT cues as Jellyfin's `TrackEvents` JSON.
        let r = Box::pin(serve(st, src, member, index, "vtt")).await;
        if !r.status().is_success() {
            return r;
        }
        let Ok(b) = axum::body::to_bytes(r.into_body(), MAX_FILE as usize).await else {
            return err(StatusCode::INTERNAL_SERVER_ERROR, "subtitle too large");
        };
        return axum::Json(json!({"TrackEvents": track_events(&String::from_utf8_lossy(&b))}))
            .into_response();
    }
    let (enc, mux, ctype) = match fmt {
        "vtt" => ("webvtt", "webvtt", "text/vtt; charset=utf-8"),
        "srt" => ("srt", "srt", "application/x-subrip; charset=utf-8"),
        "ass" | "ssa" => ("ass", "ass", "text/x-ssa; charset=utf-8"),
        _ => return err(StatusCode::NOT_FOUND, ""),
    };
    let Some((path, media)) = resolve(st, src, member).await else {
        return err(StatusCode::NOT_FOUND, "");
    };
    let Some(s) = media.stream(index).filter(|s| s.is_text_sub()) else {
        return err(StatusCode::NOT_FOUND, "");
    };
    let typed = |mut r: Response| {
        if r.status().is_success() {
            let h = r.headers_mut();
            h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ctype));
            h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        }
        r
    };
    if let Some(file) = &s.external {
        let own = match s.codec.as_str() {
            "subrip" => "srt",
            "webvtt" => "vtt",
            x => x,
        };
        if own == fmt {
            return typed(crate::stream::serve_file(file, &HeaderMap::new(), true).await);
        }
        if matches!(own, "srt" | "vtt") && matches!(fmt, "srt" | "vtt") {
            let small = tokio::fs::metadata(file)
                .await
                .is_ok_and(|m| m.len() <= MAX_FILE);
            return match tokio::fs::read(file).await {
                Ok(b) if small => typed(convert(&decode(&b), fmt == "vtt").into_response()),
                _ => err(StatusCode::NOT_FOUND, ""),
            };
        }
    }
    let Some(t) = tools() else {
        return err(
            StatusCode::SERVICE_UNAVAILABLE,
            "subtitle conversion needs ffmpeg on the server",
        );
    };
    let (input, map) = match &s.external {
        Some(p) => (p.clone(), "0:0".to_string()),
        None => (path.clone(), format!("0:{index}")),
    };
    let stamp = std::fs::metadata(&input)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let key = {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(input.as_os_str().as_encoded_bytes());
        h.update(format!("|{stamp}|{map}|{fmt}"));
        h.finalize()[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    // ponytail: never pruned (a few KB of text per track); an age limit if it ever matters.
    let dir = st.cfg().transcode.root().join("subs");
    let out = dir.join(format!("{key}.{fmt}"));
    if !out.exists() {
        if crate::config::private_dir(&dir).is_err() {
            return err(
                StatusCode::INTERNAL_SERVER_ERROR,
                "subtitle cache not writable",
            );
        }
        let tmp = dir.join(format!("{key}.tmp.{fmt}"));
        let mut cmd = tokio::process::Command::new(&t.ffmpeg);
        cmd.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y"]);
        // MicroDVD counts frames of the video.
        if s.codec == "microdvd" {
            cmd.args(["-f", "microdvd"]);
            if let Some(fps) = media.video().map(|v| v.fps).filter(|f| *f > 0.0) {
                cmd.args(["-subfps", &format!("{fps:.6}")]);
            }
        }
        let run = cmd
            .arg("-i")
            .arg(file_arg(&input))
            .args(["-map", &map, "-c:s", enc, "-f", mux])
            .arg(&tmp)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .status();
        match tokio::time::timeout(TIMEOUT, run).await {
            Ok(Ok(s)) if s.success() && std::fs::rename(&tmp, &out).is_ok() => {}
            _ => {
                let _ = std::fs::remove_file(&tmp);
                return err(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "subtitle conversion failed",
                );
            }
        }
    }
    typed(crate::stream::serve_file(&out, &HeaderMap::new(), true).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_carry_language_and_flags() {
        // file, language, forced, default, hearing impaired
        for (f, l, forced, default, hi) in [
            ("Movie.srt", None, false, false, false),
            ("Movie.en.srt", Some("en"), false, false, false),
            ("Movie.en.forced.srt", Some("en"), true, false, false),
            ("Movie.forced.eng.ass", Some("eng"), true, false, false),
            ("Movie.ENG.Default.SRT", Some("eng"), false, true, false),
            ("Movie.pt-BR.vtt", Some("pt-br"), false, false, false),
            ("Movie.English.sub", Some("eng"), false, false, false),
            ("Movie.sdh.srt", None, false, false, true),
            ("Movie.en.hi.srt", Some("en"), false, false, true),
            ("Movie.hi.srt", Some("hi"), false, false, false),
            ("Movie.de.cc.default.ssa", Some("de"), false, true, true),
            ("Movie.Commentary.srt", None, false, false, false),
        ] {
            let n = parse_name("Movie", f).unwrap_or_else(|| panic!("{f}"));
            assert_eq!(
                (
                    n.language.as_deref(),
                    n.forced,
                    n.default,
                    n.hearing_impaired
                ),
                (l, forced, default, hi),
                "{f}"
            );
        }
        for f in [
            "Movie.txt",
            "Movie 2.srt",
            "Movies.en.srt",
            "Other.srt",
            "Movie.mkv",
            "srt",
        ] {
            assert_eq!(parse_name("Movie", f), None, "{f}");
        }
    }

    #[test]
    fn sidecars_only_from_the_files_own_folder() {
        let d = tempfile::tempdir().unwrap();
        let movie = d.path().join("Film.mkv");
        std::fs::write(&movie, b"x").unwrap();
        for n in [
            "Film.srt",
            "Film.en.srt",
            "Film.eng.forced.ass",
            "Film.de.txt",
            "Filmx.srt",
            "Other.srt",
        ] {
            std::fs::write(d.path().join(n), b"1").unwrap();
        }
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("secret.srt"), b"1").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(out.path().join("secret.srt"), d.path().join("Film.fr.srt"))
            .unwrap();
        let got: Vec<String> = sidecars(&movie)
            .into_iter()
            .map(|(p, _)| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(got, ["Film.en.srt", "Film.eng.forced.ass", "Film.srt"]);
    }

    #[test]
    fn a_sub_file_is_text_or_bitmaps() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.sub");
        for (b, want) in [
            (&b"{0}{25}Hello"[..], "microdvd"),
            (b"[INFORMATION]\n[TITLE]x", "subviewer"),
            (b"\x00\x00\x01\xba\x44", "dvd_subtitle"),
            (b"", "dvd_subtitle"),
        ] {
            std::fs::write(&p, b).unwrap();
            assert_eq!(file_codec(&p, "sub"), want);
        }
        assert!(is_text("microdvd") && is_text("SUBRIP") && !is_text("PGSSUB"));
    }

    #[test]
    fn srt_and_vtt_convert_into_each_other() {
        let srt = "\u{feff}1\r\n00:00:01,000 --> 00:00:05,500\r\nHello, <i>you</i>\r\nthere\r\n\r\n2\r\n1:02:03,5 --> 01:02:04,000\r\nBye\r\n";
        let vtt = convert(&decode(srt.as_bytes()), true);
        assert_eq!(
            vtt,
            "WEBVTT\n\n00:00:01.000 --> 00:00:05.500\nHello, <i>you</i>\nthere\n\n01:02:03.500 --> 01:02:04.000\nBye\n\n"
        );
        assert_eq!(
            convert(&vtt, false),
            "1\n00:00:01,000 --> 00:00:05,500\nHello, <i>you</i>\nthere\n\n2\n01:02:03,500 --> 01:02:04,000\nBye\n\n"
        );
        // Junk gives an empty file, never a panic.
        assert_eq!(
            convert("x --> y\n99999999999999999999:1,1 --> 1", true),
            "WEBVTT\n\n"
        );
        assert_eq!(decode(b"caf\xe9"), "caf\u{e9}");
        assert_eq!(decode(b"\xff\xfeh\0i\0"), "hi");
    }

    #[test]
    fn webvtt_as_track_events() {
        let e = track_events(
            "WEBVTT\r\n\r\nNOTE x\r\n\r\n00:01.000 --> 00:05.500\r\nline one\r\n\r\n2\r\n01:00:06.000 --> 01:00:12.000 align:start\r\nline two\r\nand three\r\n",
        );
        assert_eq!(e.len(), 2);
        assert_eq!(e[0]["Text"], "line one");
        assert_eq!(e[0]["StartPositionTicks"], 10_000_000);
        assert_eq!(e[0]["EndPositionTicks"], 55_000_000);
        assert_eq!(e[1]["Text"], "line two\nand three");
        assert_eq!(e[1]["StartPositionTicks"], 36_060_000_000i64);
    }

    #[test]
    fn delivery_per_stream() {
        let pgs = json!({"SubtitleProfiles": [{"Format": "pgssub", "Method": "Embed"}, {"Format": "ass", "Method": "External"}]});
        let source = json!({"Id": "ms", "MediaStreams": [
            {"Type": "Video", "Index": 0, "Codec": "h264"},
            {"Type": "Subtitle", "Index": 2, "Codec": "subrip", "DeliveryMethod": "Encode", "DisplayTitle": "English"},
            {"Type": "Subtitle", "Index": 3, "Codec": "ass", "DeliveryMethod": "Hls", "DisplayTitle": "Signs"},
            {"Type": "Subtitle", "Index": 4, "Codec": "PGSSUB", "DeliveryMethod": "Encode", "DeliveryUrl": "/x", "DisplayTitle": "German"},
            {"Type": "Subtitle", "Index": 5, "Codec": "DVDSUB", "IsExternal": true},
        ]});
        let g = Gid::of("x");
        let mut s = source.clone();
        deliver(&mut s, g, Some("T"), &pgs, true);
        let m = &s["MediaStreams"];
        assert_eq!(m[0], source["MediaStreams"][0]);
        assert_eq!(m[1]["DeliveryMethod"], "External");
        assert_eq!(
            m[1]["DeliveryUrl"],
            format!("/Videos/{g}/ms/Subtitles/2/0/Stream.vtt?ApiKey=T")
        );
        assert_eq!(m[1]["DisplayTitle"], "English");
        assert!(m[2]["DeliveryUrl"].as_str().unwrap().contains("Stream.ass"));
        assert_eq!(m[3]["DeliveryMethod"], "Embed");
        assert!(m[3].get("DeliveryUrl").is_none());
        assert_eq!(m[3]["SupportsExternalStream"], false);
        assert_eq!(m[3]["DisplayTitle"], "German (Embedded only)");
        assert_eq!(
            m[4]["DisplayTitle"],
            "DVDSUB (Not supported on this device)"
        );
        // A client without a PGS decoder, and embedded text without ffmpeg.
        let mut s = source.clone();
        deliver(&mut s, g, None, &json!({"SubtitleProfiles": []}), false);
        let m = &s["MediaStreams"];
        assert_eq!(
            m[3]["DisplayTitle"],
            "German (Not supported on this device)"
        );
        assert_eq!(m[1]["DeliveryMethod"], "Embed");
        assert_eq!(m[1]["SupportsExternalStream"], false);
    }
}
