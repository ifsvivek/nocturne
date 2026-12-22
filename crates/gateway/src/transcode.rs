//! Playback of local files for clients that cannot play them as they are: what a file holds (ffprobe), what the client can play (its `DeviceProfile`), and HLS from the system `ffmpeg` when the answer is "not this file".
//!
//! * [`local_media`]: ffprobe of a file (cached by size and mtime) plus its subtitle sidecars, as Jellyfin `MediaStreams`.
//! * [`decide`]: DirectPlay / DirectStream / Transcode from the client's `DeviceProfile` the way a Jellyfin server answers `PlaybackInfo` (`SupportsDirectPlay`, `SupportsDirectStream`, `SupportsTranscoding`, `TranscodingUrl`, `TranscodeReasons`). A remux (codecs fine, container not) is an HLS transcode that copies the streams, as on Jellyfin 10.9+.
//! * [`Plan`]: the typed transcode parameters. They go into the `TranscodingUrl` and come back parsed into the same types; the ffmpeg command line ([`args`]) is built from those types and the index's path only, never from a client string, and ffmpeg runs without a shell.
//! * [`Jobs`]: one ffmpeg per (token, play session, item, plan) writing HLS segments into the transcode cache (never next to the media). A segment request far from what ffmpeg is writing restarts it at that segment (seeking); ffmpeg is paused (SIGSTOP) when far ahead of the client, killed on `/Sessions/Playing/Stopped`, `DELETE /Videos/ActiveEncodings`, after an idle timeout and on shutdown. Concurrent transcodes are capped per token and globally; the cache is size-capped.
//! * Subtitles: text subtitles (embedded or sidecar) are served as WebVTT/SRT/ASS through `/Videos/{id}/{msid}/Subtitles/{index}/Stream.{fmt}`; image subtitles are burned in when chosen.
//!
//! ffmpeg and ffprobe are optional run-time dependencies found on `PATH`: without them local files play only where the client plays them directly.
use crate::auth::AuthCtx;
use crate::idmap::Gid;
use crate::lists::Query;
use nocturne_core::source::SourceId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// Segment length in seconds (Jellyfin uses 6 for HLS too).
pub const SEG: u32 = 6;
const TICKS: i64 = 10_000_000;
/// A request this many segments past what ffmpeg has written waits; further away it restarts ffmpeg there.
const AHEAD: u32 = 5;
/// ffmpeg is paused this many segments ahead of the client and resumed below [`RESUME_AT`].
const PAUSE_AT: u32 = 40;
const RESUME_AT: u32 = 20;
/// A job nobody asked anything of for this long is stopped and its files removed.
const IDLE: Duration = Duration::from_secs(120);
/// How long a request waits for its segment (the first one of a 4K AV1 file in software takes a while).
const WAIT: Duration = Duration::from_secs(90);
const PER_TOKEN: usize = 2;
const SUB_TIMEOUT: Duration = Duration::from_secs(120);

// ---------------------------------------------------------------- settings

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HwAccel {
    #[default]
    None,
    Vaapi,
    Nvenc,
    Qsv,
}

/// `[gateway.transcode]` in `server.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Transcode local files when the client cannot play them (needs ffmpeg). Off: direct play only.
    pub enabled: bool,
    /// Hardware encoder; falls back to software when it fails to start.
    pub hwaccel: HwAccel,
    /// Transcodes running at once, all clients together.
    pub max_transcodes: u32,
    /// Size cap of the transcode cache in MiB.
    pub cache_mb: u64,
    /// Default `$XDG_CACHE_HOME/nocturne/server/transcode`.
    pub cache_dir: Option<PathBuf>,
    /// ffmpeg threads per transcode (decoding, filters and encoding each); 0: half the CPUs, at least 2.
    pub threads: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: true,
            hwaccel: HwAccel::None,
            max_transcodes: 2,
            cache_mb: 10 * 1024,
            cache_dir: None,
            threads: 0,
        }
    }
}

impl Settings {
    /// `threads`, or half the CPUs (at least 2), so a transcode never takes the whole machine.
    pub fn threads(&self) -> u32 {
        if self.threads > 0 {
            return self.threads;
        }
        let cpus = std::thread::available_parallelism().map_or(2, |n| n.get() as u32);
        (cpus / 2).max(2)
    }

    fn root(&self) -> PathBuf {
        self.cache_dir.clone().unwrap_or_else(|| {
            nocturne_session::paths::cache_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("server")
                .join("transcode")
        })
    }
}

// ---------------------------------------------------------------- tools

pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
    encoders: String,
    filters: String,
    render_node: Option<PathBuf>,
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

fn listing(ffmpeg: &Path, what: &str) -> String {
    std::process::Command::new(ffmpeg)
        .args(["-hide_banner", what])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// ffmpeg and ffprobe from `PATH`, looked up once. `None` (and one log line) when either is missing.
pub fn tools() -> Option<&'static Tools> {
    static T: OnceLock<Option<Tools>> = OnceLock::new();
    T.get_or_init(|| {
        let (Some(ffmpeg), Some(ffprobe)) = (which("ffmpeg"), which("ffprobe")) else {
            crate::glog!(
                "ffmpeg/ffprobe not found: local files play only on clients that play them directly; install ffmpeg to transcode"
            );
            return None;
        };
        let render_node = std::fs::read_dir("/dev/dri").ok().and_then(|d| {
            let mut v: Vec<PathBuf> = d
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("renderD"))
                })
                .collect();
            v.sort();
            v.into_iter().next()
        });
        Some(Tools {
            encoders: listing(&ffmpeg, "-encoders"),
            filters: listing(&ffmpeg, "-filters"),
            ffmpeg,
            ffprobe,
            render_node,
        })
    })
    .as_ref()
}

fn listed(text: &str, name: &str) -> bool {
    text.lines()
        .any(|l| l.split_whitespace().nth(1) == Some(name))
}

impl Tools {
    pub fn has_encoder(&self, e: &str) -> bool {
        listed(&self.encoders, e)
    }
    pub fn has_filter(&self, f: &str) -> bool {
        listed(&self.filters, f)
    }
    fn tonemapper(&self) -> Tonemap {
        if self.has_filter("zscale") && self.has_filter("tonemap") {
            Tonemap::Zscale
        } else if self.has_filter("libplacebo") {
            Tonemap::Placebo
        } else {
            Tonemap::Plain
        }
    }
    /// The hardware encoder asked for, when this ffmpeg has it (and VAAPI a render node).
    fn hw(&self, want: HwAccel) -> HwAccel {
        let ok = match want {
            HwAccel::None => false,
            HwAccel::Vaapi => self.has_encoder("h264_vaapi") && self.render_node.is_some(),
            HwAccel::Nvenc => self.has_encoder("h264_nvenc"),
            HwAccel::Qsv => self.has_encoder("h264_qsv"),
        };
        if ok { want } else { HwAccel::None }
    }
}

// ---------------------------------------------------------------- probe

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Video,
    Audio,
    Subtitle,
    Other,
}

#[derive(Clone, Debug, Default)]
pub struct Stream {
    /// ffprobe stream index; sidecars follow the embedded streams.
    pub index: u32,
    pub kind: Kind,
    /// ffprobe codec name (`h264`, `hevc`, `av1`, `aac`, `subrip`, `hdmv_pgs_subtitle`, ...).
    pub codec: String,
    pub profile: String,
    pub level: Option<i64>,
    pub width: u32,
    pub height: u32,
    pub bit_depth: u32,
    pub pix_fmt: String,
    pub transfer: String,
    pub primaries: String,
    pub color_space: String,
    /// `DOVI configuration record` compatibility id when the stream has one.
    pub dovi: Option<i64>,
    pub fps: f64,
    pub interlaced: bool,
    pub channels: u32,
    pub layout: String,
    pub sample_rate: u32,
    pub bitrate: u64,
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
    pub forced: bool,
    /// A sidecar file (subtitles only).
    pub external: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct Media {
    /// Jellyfin container name from the file name (`mkv`, `mp4`, `webm`, `ts`, ...).
    pub container: String,
    pub duration: f64,
    pub bitrate: u64,
    pub size: u64,
    pub streams: Vec<Stream>,
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn ratio(s: &str) -> f64 {
    match s.split_once('/') {
        Some((a, b)) => {
            let (a, b) = (
                a.parse::<f64>().unwrap_or(0.0),
                b.parse::<f64>().unwrap_or(0.0),
            );
            if b > 0.0 { a / b } else { 0.0 }
        }
        None => s.parse().unwrap_or(0.0),
    }
}

fn container_of(p: &Path) -> String {
    let e = p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match e.as_str() {
        "m4v" => "mp4".into(),
        "m2ts" | "mts" => "m2ts".into(),
        _ => e,
    }
}

/// ffprobe's JSON (`-show_format -show_streams`) as [`Media`].
pub fn parse_probe(v: &Value, container: &str, size: u64) -> Media {
    let f = &v["format"];
    let duration = num(&f["duration"]).unwrap_or(0.0);
    let bitrate = num(&f["bit_rate"]).map_or_else(
        || {
            if duration > 0.0 {
                (size as f64 * 8.0 / duration) as u64
            } else {
                0
            }
        },
        |b| b as u64,
    );
    let mut streams = vec![];
    for s in v["streams"].as_array().into_iter().flatten() {
        let tag = |k: &str| {
            s["tags"].as_object().and_then(|t| {
                t.iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case(k))
                    .and_then(|(_, v)| v.as_str())
                    .map(str::to_string)
            })
        };
        let disp = |k: &str| s["disposition"][k].as_i64() == Some(1);
        let pix_fmt = s["pix_fmt"].as_str().unwrap_or("").to_string();
        let kind = match s["codec_type"].as_str() {
            Some("video") if !disp("attached_pic") => Kind::Video,
            Some("audio") => Kind::Audio,
            Some("subtitle") => Kind::Subtitle,
            _ => Kind::Other,
        };
        let bit_depth = num(&s["bits_per_raw_sample"])
            .map(|b| b as u32)
            .filter(|b| *b > 0)
            .unwrap_or(if pix_fmt.contains("12") {
                12
            } else if pix_fmt.contains("10") {
                10
            } else {
                8
            });
        let dovi = s["side_data_list"].as_array().and_then(|l| {
            l.iter()
                .find(|d| {
                    d["side_data_type"]
                        .as_str()
                        .is_some_and(|t| t.contains("DOVI"))
                })
                .map(|d| d["dv_bl_signal_compatibility_id"].as_i64().unwrap_or(0))
        });
        streams.push(Stream {
            index: s["index"].as_u64().unwrap_or(0) as u32,
            kind,
            codec: s["codec_name"].as_str().unwrap_or("").to_ascii_lowercase(),
            profile: s["profile"].as_str().unwrap_or("").to_string(),
            level: s["level"].as_i64().filter(|l| *l > 0),
            width: s["width"].as_u64().unwrap_or(0) as u32,
            height: s["height"].as_u64().unwrap_or(0) as u32,
            bit_depth: if kind == Kind::Video { bit_depth } else { 0 },
            pix_fmt,
            transfer: s["color_transfer"].as_str().unwrap_or("").to_string(),
            primaries: s["color_primaries"].as_str().unwrap_or("").to_string(),
            color_space: s["color_space"].as_str().unwrap_or("").to_string(),
            dovi,
            fps: ratio(
                s["avg_frame_rate"]
                    .as_str()
                    .filter(|r| ratio(r) > 0.0)
                    .or(s["r_frame_rate"].as_str())
                    .unwrap_or(""),
            ),
            interlaced: s["field_order"]
                .as_str()
                .is_some_and(|f| !matches!(f, "progressive" | "unknown" | "")),
            channels: s["channels"].as_u64().unwrap_or(0) as u32,
            layout: s["channel_layout"].as_str().unwrap_or("").to_string(),
            sample_rate: num(&s["sample_rate"]).unwrap_or(0.0) as u32,
            bitrate: num(&s["bit_rate"])
                .or_else(|| tag("BPS").and_then(|b| b.parse().ok()))
                .unwrap_or(0.0) as u64,
            language: tag("language").filter(|l| !l.eq_ignore_ascii_case("und")),
            title: tag("title"),
            default: disp("default"),
            forced: disp("forced"),
            external: None,
        });
    }
    Media {
        container: container.into(),
        duration,
        bitrate,
        size,
        streams,
    }
}

type ProbeKey = (u64, Option<SystemTime>);
type Probes = Mutex<HashMap<PathBuf, (ProbeKey, Arc<Media>)>>;
fn probes() -> &'static Probes {
    static P: OnceLock<Probes> = OnceLock::new();
    P.get_or_init(Default::default)
}

fn probe_file(path: &Path) -> Option<Arc<Media>> {
    let meta = std::fs::metadata(path).ok()?;
    let key = (meta.len(), meta.modified().ok());
    if let Some((k, m)) = probes().lock().unwrap().get(path)
        && *k == key
    {
        return Some(m.clone());
    }
    let out = std::process::Command::new(&tools()?.ffprobe)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(file_arg(path))
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v: Value = serde_json::from_slice(&out.stdout).ok()?;
    let m = Arc::new(parse_probe(&v, &container_of(path), meta.len()));
    let mut c = probes().lock().unwrap();
    // ponytail: cleared when full, an LRU if libraries ever outgrow it.
    if c.len() >= 4096 {
        c.clear();
    }
    c.insert(path.to_path_buf(), (key, m.clone()));
    Some(m)
}

/// `file:` keeps a path from being read as an option or another protocol.
fn file_arg(p: &Path) -> OsString {
    let mut s = OsString::from("file:");
    s.push(p.as_os_str());
    s
}

const SUB_EXT: [&str; 4] = ["srt", "ass", "ssa", "vtt"];

fn sub_codec(ext: &str) -> &'static str {
    match ext {
        "srt" => "subrip",
        "ass" => "ass",
        "ssa" => "ssa",
        _ => "webvtt",
    }
}

/// Subtitle files next to `media` (`Name.srt`, `Name.en.srt`, `Name.eng.forced.ass`), only from its own directory (a symlink out of it is ignored).
pub fn sidecars(media: &Path) -> Vec<(PathBuf, Option<String>, bool)> {
    let (Some(dir), Some(stem)) = (media.parent(), media.file_stem().and_then(|s| s.to_str()))
    else {
        return vec![];
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let canon_dir = std::fs::canonicalize(dir).ok();
    let mut out = vec![];
    for e in rd.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(rest) = name.strip_prefix(stem).and_then(|r| r.strip_prefix('.')) else {
            continue;
        };
        let mut parts: Vec<&str> = rest.split('.').collect();
        let ext = parts.pop().unwrap_or("").to_ascii_lowercase();
        if !SUB_EXT.contains(&ext.as_str()) {
            continue;
        }
        let p = e.path();
        if std::fs::canonicalize(&p)
            .ok()
            .and_then(|c| c.parent().map(Path::to_path_buf))
            != canon_dir
        {
            continue;
        }
        let forced = parts.iter().any(|x| x.eq_ignore_ascii_case("forced"));
        let lang = parts
            .iter()
            .find(|x| (2..=3).contains(&x.len()) && x.chars().all(|c| c.is_ascii_alphabetic()))
            .map(|x| x.to_ascii_lowercase());
        out.push((p, lang, forced));
    }
    out.sort();
    out
}

/// What a local file holds: the cached probe plus its sidecar subtitles and `extra` (subtitles the library downloaded for it). `None` without ffprobe or when the file is not media. Blocking.
pub fn local_media(path: &Path, extra: Vec<PathBuf>) -> Option<Arc<Media>> {
    let base = probe_file(path)?;
    let mut subs = sidecars(path);
    subs.extend(extra.into_iter().filter_map(|p| {
        let ext = p.extension()?.to_str()?.to_ascii_lowercase();
        SUB_EXT.contains(&ext.as_str()).then_some((p, None, false))
    }));
    if subs.is_empty() {
        return Some(base);
    }
    let mut m = (*base).clone();
    let first = m.streams.iter().map(|s| s.index + 1).max().unwrap_or(0);
    for (next, (p, language, forced)) in (first..).zip(subs) {
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        m.streams.push(Stream {
            index: next,
            kind: Kind::Subtitle,
            codec: sub_codec(&ext).into(),
            language,
            forced,
            external: Some(p),
            ..Default::default()
        });
    }
    Some(Arc::new(m))
}

// ---------------------------------------------------------------- streams as Jellyfin sees them

impl Stream {
    pub fn is_text_sub(&self) -> bool {
        self.kind == Kind::Subtitle
            && matches!(
                self.codec.as_str(),
                "subrip" | "srt" | "ass" | "ssa" | "webvtt" | "mov_text" | "text"
            )
    }

    pub fn is_hdr(&self) -> bool {
        self.range_type() != "SDR"
    }

    /// Jellyfin `VideoRangeType`.
    pub fn range_type(&self) -> &'static str {
        match self.dovi {
            Some(1) => return "DOVIWithHDR10",
            Some(4) => return "DOVIWithHLG",
            Some(2) => return "DOVIWithSDR",
            Some(_) => return "DOVI",
            None => {}
        }
        match self.transfer.as_str() {
            "smpte2084" => "HDR10",
            "arib-std-b67" => "HLG",
            _ => "SDR",
        }
    }

    /// The codec as Jellyfin names it in `MediaStreams`.
    pub fn jf_codec(&self) -> String {
        match self.codec.as_str() {
            "hdmv_pgs_subtitle" => "PGSSUB".into(),
            "dvd_subtitle" => "DVDSUB".into(),
            "dvb_subtitle" => "DVBSUB".into(),
            c => c.into(),
        }
    }
}

fn lang_name(code: &str) -> String {
    const NAMES: [(&str, &str); 18] = [
        ("en", "English"),
        ("eng", "English"),
        ("de", "German"),
        ("ger", "German"),
        ("deu", "German"),
        ("fr", "French"),
        ("fre", "French"),
        ("fra", "French"),
        ("es", "Spanish"),
        ("spa", "Spanish"),
        ("it", "Italian"),
        ("ita", "Italian"),
        ("ja", "Japanese"),
        ("jpn", "Japanese"),
        ("hi", "Hindi"),
        ("hin", "Hindi"),
        ("pt", "Portuguese"),
        ("por", "Portuguese"),
    ];
    NAMES
        .iter()
        .find(|(c, _)| c.eq_ignore_ascii_case(code))
        .map_or_else(|| code.to_ascii_uppercase(), |(_, n)| (*n).to_string())
}

fn layout_name(s: &Stream) -> String {
    match s.channels {
        1 => "Mono".into(),
        2 => "Stereo".into(),
        6 => "5.1".into(),
        8 => "7.1".into(),
        0 => String::new(),
        n => format!("{n} ch"),
    }
}

fn display_title(s: &Stream) -> String {
    match s.kind {
        Kind::Video => {
            let res = match s.height {
                h if h >= 2000 || s.width >= 3800 => "4K",
                h if h >= 1000 || s.width >= 1900 => "1080p",
                h if h >= 700 || s.width >= 1260 => "720p",
                h if h >= 560 => "576p",
                h if h >= 470 => "480p",
                _ => "SD",
            };
            let range = s.range_type();
            let mut t = format!("{res} {}", s.codec.to_ascii_uppercase());
            if range != "SDR" {
                t.push(' ');
                t.push_str(range);
            }
            t
        }
        Kind::Audio | Kind::Subtitle => {
            let mut parts: Vec<String> = vec![];
            if let Some(l) = &s.language {
                parts.push(lang_name(l));
            }
            if let Some(t) = s.title.as_ref().filter(|t| !t.trim().is_empty()) {
                parts.push(t.clone());
            }
            parts.push(s.jf_codec().to_ascii_uppercase());
            if s.kind == Kind::Audio {
                let l = layout_name(s);
                if !l.is_empty() {
                    parts.push(l);
                }
            }
            if s.forced {
                parts.push("Forced".into());
            }
            if s.default {
                parts.push("Default".into());
            }
            if s.external.is_some() {
                parts.push("External".into());
            }
            parts.join(" - ")
        }
        Kind::Other => s.codec.clone(),
    }
}

/// `MediaStreams` of a media source (no URLs: [`add_urls`] puts those in after the ids are rewritten).
pub fn streams_json(m: &Media) -> Vec<Value> {
    m.streams
        .iter()
        .filter(|s| s.kind != Kind::Other)
        .map(|s| {
            let mut v = json!({
                "Index": s.index,
                "Codec": s.jf_codec(),
                "Type": match s.kind { Kind::Video => "Video", Kind::Audio => "Audio", _ => "Subtitle" },
                "IsDefault": s.default,
                "IsForced": s.forced,
                "IsExternal": s.external.is_some(),
                "IsInterlaced": s.interlaced,
                "DisplayTitle": display_title(s),
                "IsTextSubtitleStream": s.is_text_sub(),
                "SupportsExternalStream": s.is_text_sub(),
                "IsHearingImpaired": false,
            });
            if let Some(l) = &s.language {
                v["Language"] = l.clone().into();
            }
            if let Some(t) = &s.title {
                v["Title"] = t.clone().into();
            }
            if s.bitrate > 0 {
                v["BitRate"] = s.bitrate.into();
            }
            match s.kind {
                Kind::Video => {
                    v["Width"] = s.width.into();
                    v["Height"] = s.height.into();
                    v["BitDepth"] = s.bit_depth.into();
                    v["PixelFormat"] = s.pix_fmt.clone().into();
                    v["Profile"] = s.profile.clone().into();
                    if let Some(l) = s.level {
                        v["Level"] = l.into();
                    }
                    v["AverageFrameRate"] = s.fps.into();
                    v["RealFrameRate"] = s.fps.into();
                    v["VideoRange"] = if s.is_hdr() { "HDR" } else { "SDR" }.into();
                    v["VideoRangeType"] = s.range_type().into();
                    v["ColorTransfer"] = s.transfer.clone().into();
                    v["ColorPrimaries"] = s.primaries.clone().into();
                    v["ColorSpace"] = s.color_space.clone().into();
                    v["IsAVC"] = (s.codec == "h264").into();
                    v["IsAnamorphic"] = false.into();
                    v["AspectRatio"] = aspect(s.width, s.height).into();
                }
                Kind::Audio => {
                    v["Channels"] = s.channels.into();
                    v["ChannelLayout"] = s.layout.clone().into();
                    v["SampleRate"] = s.sample_rate.into();
                    if !s.profile.is_empty() {
                        v["Profile"] = s.profile.clone().into();
                    }
                }
                _ => {}
            }
            v
        })
        .collect()
}

fn aspect(w: u32, h: u32) -> String {
    fn gcd(a: u32, b: u32) -> u32 {
        if b == 0 { a } else { gcd(b, a % b) }
    }
    let g = gcd(w, h).max(1);
    format!("{}:{}", w / g, h / g)
}

// ---------------------------------------------------------------- the client's profile

/// What the client asked in `PlaybackInfo` (query and body).
#[derive(Clone, Debug)]
pub struct Want {
    pub profile: Value,
    pub max_bitrate: Option<u64>,
    pub audio: Option<u32>,
    /// `SubtitleStreamIndex`; `None` or -1: no subtitles.
    pub sub: Option<u32>,
    pub direct_play: bool,
    pub direct_stream: bool,
    pub transcoding: bool,
    pub video_copy: bool,
    pub audio_copy: bool,
    pub max_channels: Option<u32>,
}

impl Default for Want {
    fn default() -> Self {
        Self {
            profile: Value::Null,
            max_bitrate: None,
            audio: None,
            sub: None,
            direct_play: true,
            direct_stream: true,
            transcoding: true,
            video_copy: true,
            audio_copy: true,
            max_channels: None,
        }
    }
}

impl Want {
    /// Values from the query win over the body (jellyfin-web sends both; the Kotlin SDK and Swiftfin only the body).
    pub fn from_request(q: &Query, body: &Value) -> Self {
        let get = |k: &str| -> Option<String> {
            q.get(k).map(str::to_string).or_else(|| match &body[k] {
                Value::String(s) => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                Value::Bool(b) => Some(b.to_string()),
                _ => None,
            })
        };
        let flag = |k: &str| get(k).is_none_or(|v| !v.eq_ignore_ascii_case("false"));
        let int = |k: &str| get(k).and_then(|v| v.trim().parse::<i64>().ok());
        let profile = body
            .get("DeviceProfile")
            .filter(|p| p.is_object())
            .cloned()
            .unwrap_or(Value::Null);
        let max_bitrate = int("MaxStreamingBitrate")
            .or_else(|| num(&profile["MaxStreamingBitrate"]).map(|b| b as i64))
            .filter(|b| *b > 0)
            .map(|b| b as u64);
        Self {
            max_bitrate,
            audio: int("AudioStreamIndex")
                .filter(|i| *i >= 0)
                .map(|i| i as u32),
            sub: int("SubtitleStreamIndex")
                .filter(|i| *i >= 0)
                .map(|i| i as u32),
            direct_play: flag("EnableDirectPlay"),
            direct_stream: flag("EnableDirectStream"),
            transcoding: flag("EnableTranscoding"),
            video_copy: flag("AllowVideoStreamCopy"),
            audio_copy: flag("AllowAudioStreamCopy"),
            max_channels: int("MaxAudioChannels").filter(|c| *c > 0).map(|c| c as u32),
            profile,
        }
    }
}

fn norm_codec(c: &str) -> String {
    let c = c.trim().to_ascii_lowercase();
    match c.as_str() {
        "h265" => "hevc".into(),
        "dca" => "dts".into(),
        "mpeg2" => "mpeg2video".into(),
        _ => c,
    }
}

fn csv(v: &Value) -> Vec<String> {
    v.as_str()
        .unwrap_or("")
        .split(',')
        .map(norm_codec)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Empty list: anything.
fn has(list: &[String], x: &str) -> bool {
    list.is_empty() || list.iter().any(|l| *l == norm_codec(x))
}

fn container_ok(list: &[String], ours: &str) -> bool {
    let aliases: &[&str] = match ours {
        "mp4" => &["mp4", "m4v", "mov"],
        "mov" => &["mov", "mp4"],
        "mkv" => &["mkv", "matroska"],
        "webm" => &["webm"],
        "ts" => &["ts", "mpegts"],
        "m2ts" => &["m2ts", "ts", "mpegts"],
        o => return has(list, o),
    };
    list.is_empty() || aliases.iter().any(|a| list.iter().any(|l| l == a))
}

struct Facts<'a> {
    v: Option<&'a Stream>,
    a: Option<&'a Stream>,
    secondary_audio: bool,
    bitrate: u64,
}

fn prop(f: &Facts, name: &str) -> Option<String> {
    let v = f.v;
    let a = f.a;
    let s = |x: u64| (x > 0).then(|| x.to_string());
    match name {
        "Width" => v.and_then(|v| s(v.width.into())),
        "Height" => v.and_then(|v| s(v.height.into())),
        "VideoBitDepth" => v.and_then(|v| s(v.bit_depth.into())),
        "VideoLevel" => v.and_then(|v| v.level.map(|l| l.to_string())),
        "VideoProfile" => v.map(|v| v.profile.clone()).filter(|p| !p.is_empty()),
        "VideoRangeType" => v.map(|v| v.range_type().to_string()),
        "VideoBitrate" => v.and_then(|v| s(if v.bitrate > 0 { v.bitrate } else { f.bitrate })),
        "VideoFramerate" => v
            .map(|v| v.fps.to_string())
            .filter(|_| v.is_some_and(|v| v.fps > 0.0)),
        "IsInterlaced" => v.map(|v| v.interlaced.to_string()),
        "IsAnamorphic" => Some("false".into()),
        "IsAvc" => v.map(|v| (v.codec == "h264").to_string()),
        "AudioChannels" => a.and_then(|a| s(a.channels.into())),
        "AudioBitrate" => a.and_then(|a| s(a.bitrate)),
        "AudioSampleRate" => a.and_then(|a| s(a.sample_rate.into())),
        "AudioProfile" => a.map(|a| a.profile.clone()).filter(|p| !p.is_empty()),
        "IsSecondaryAudio" => Some(f.secondary_audio.to_string()),
        _ => None,
    }
}

fn cond_ok(c: &Value, f: &Facts) -> bool {
    let Some(actual) = c["Property"].as_str().and_then(|p| prop(f, p)) else {
        return !c["IsRequired"].as_bool().unwrap_or(false);
    };
    let want = match &c["Value"] {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => return true,
    };
    let eq = |w: &str| match (actual.parse::<f64>(), w.trim().parse::<f64>()) {
        (Ok(a), Ok(b)) => (a - b).abs() < 1e-6,
        _ => actual.trim().eq_ignore_ascii_case(w.trim()),
    };
    let cmp = |ok: fn(f64, f64) -> bool| match (actual.parse::<f64>(), want.trim().parse::<f64>()) {
        (Ok(a), Ok(b)) => ok(a, b),
        _ => true,
    };
    match c["Condition"].as_str().unwrap_or("") {
        "Equals" => eq(&want),
        "NotEquals" => !eq(&want),
        "EqualsAny" => want.split('|').any(eq),
        "LessThanEqual" => cmp(|a, b| a <= b),
        "GreaterThanEqual" => cmp(|a, b| a >= b),
        _ => true,
    }
}

fn reason_of(property: &str) -> &'static str {
    match property {
        "VideoProfile" => "VideoProfileNotSupported",
        "VideoLevel" => "VideoLevelNotSupported",
        "VideoBitDepth" => "VideoBitDepthNotSupported",
        "Width" | "Height" => "VideoResolutionNotSupported",
        "VideoBitrate" => "VideoBitrateNotSupported",
        "VideoFramerate" => "VideoFramerateNotSupported",
        "VideoRangeType" => "VideoRangeTypeNotSupported",
        "IsInterlaced" => "InterlacedVideoNotSupported",
        "AudioChannels" => "AudioChannelsNotSupported",
        "AudioBitrate" => "AudioBitrateNotSupported",
        "AudioSampleRate" => "AudioSampleRateNotSupported",
        "AudioProfile" => "AudioProfileNotSupported",
        "IsSecondaryAudio" => "SecondaryAudioNotSupported",
        _ => "UnknownVideoStreamInfo",
    }
}

/// The client's `CodecProfiles` of `typ` (`Video`, `VideoAudio`) for `codec` in `container` (`""`: any): the first failing condition's reason.
fn codec_conditions(
    p: &Value,
    typ: &str,
    codec: &str,
    container: &str,
    f: &Facts,
) -> Result<(), &'static str> {
    for cp in p["CodecProfiles"].as_array().into_iter().flatten() {
        if !cp["Type"]
            .as_str()
            .is_some_and(|t| t.eq_ignore_ascii_case(typ))
            || !has(&csv(&cp["Codec"]), codec)
            || !(container.is_empty() || container_ok(&csv(&cp["Container"]), container))
        {
            continue;
        }
        let applies = cp["ApplyConditions"]
            .as_array()
            .is_none_or(|a| a.iter().all(|c| cond_ok(c, f)));
        if !applies {
            continue;
        }
        for c in cp["Conditions"].as_array().into_iter().flatten() {
            if !cond_ok(c, f) {
                return Err(reason_of(c["Property"].as_str().unwrap_or("")));
            }
        }
    }
    Ok(())
}

/// How a subtitle reaches the client.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubMethod {
    External,
    Embed,
    Encode,
}

fn sub_formats(codec: &str) -> &'static [&'static str] {
    match codec {
        "subrip" | "srt" => &["srt", "subrip"],
        "webvtt" => &["vtt", "webvtt"],
        "ass" => &["ass"],
        "ssa" => &["ssa"],
        "mov_text" => &["mov_text"],
        "hdmv_pgs_subtitle" => &["pgssub", "pgs"],
        "dvd_subtitle" => &["dvdsub", "vobsub"],
        "dvb_subtitle" => &["dvbsub"],
        _ => &[],
    }
}

fn sub_profile(p: &Value, fmt: &str, method: &str) -> bool {
    p["SubtitleProfiles"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|s| {
            s["Method"]
                .as_str()
                .is_some_and(|m| m.eq_ignore_ascii_case(method))
                && s["Format"]
                    .as_str()
                    .is_some_and(|f| f.eq_ignore_ascii_case(fmt))
        })
}

/// Text subtitles always go out as files (converted as needed); image subtitles stay in the file when the client renders them from the container (direct play only) and are burned in otherwise.
pub fn sub_method(p: &Value, s: &Stream, direct: bool) -> SubMethod {
    if s.is_text_sub() {
        return SubMethod::External;
    }
    if direct
        && (p.is_null()
            || sub_formats(&s.codec)
                .iter()
                .any(|f| sub_profile(p, f, "Embed")))
    {
        return SubMethod::Embed;
    }
    SubMethod::Encode
}

/// The format a text subtitle is served in: its own when the client takes that format as a file, else WebVTT.
pub fn sub_format(p: &Value, s: &Stream) -> &'static str {
    match s.codec.as_str() {
        "ass" if sub_profile(p, "ass", "External") => "ass",
        "ssa" if sub_profile(p, "ssa", "External") => "ssa",
        "subrip" if !sub_profile(p, "vtt", "External") && sub_profile(p, "srt", "External") => {
            "srt"
        }
        _ => "vtt",
    }
}

// ---------------------------------------------------------------- the decision

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VOut {
    Copy,
    H264,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AOut {
    Copy,
    Aac,
    Mp3,
    Ac3,
    Eac3,
    Opus,
    Flac,
}

impl AOut {
    fn name(self) -> &'static str {
        match self {
            AOut::Copy => "copy",
            AOut::Aac => "aac",
            AOut::Mp3 => "mp3",
            AOut::Ac3 => "ac3",
            AOut::Eac3 => "eac3",
            AOut::Opus => "opus",
            AOut::Flac => "flac",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        [
            AOut::Copy,
            AOut::Aac,
            AOut::Mp3,
            AOut::Ac3,
            AOut::Eac3,
            AOut::Opus,
            AOut::Flac,
        ]
        .into_iter()
        .find(|a| a.name().eq_ignore_ascii_case(s))
    }
    fn encoder(self) -> &'static str {
        match self {
            AOut::Copy => "copy",
            AOut::Aac => "aac",
            AOut::Mp3 => "libmp3lame",
            AOut::Ac3 => "ac3",
            AOut::Eac3 => "eac3",
            AOut::Opus => "libopus",
            AOut::Flac => "flac",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seg {
    Ts,
    Mp4,
}

impl Seg {
    pub fn ext(self) -> &'static str {
        match self {
            Seg::Ts => "ts",
            Seg::Mp4 => "mp4",
        }
    }
}

/// The typed transcode parameters: what goes into `TranscodingUrl` and comes back from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub video: VOut,
    pub audio: AOut,
    pub audio_index: Option<u32>,
    /// An image subtitle to burn in.
    pub burn_sub: Option<u32>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub video_bitrate: u32,
    pub audio_bitrate: u32,
    pub channels: u32,
    pub seg: Seg,
}

impl Plan {
    pub fn pairs(&self) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = vec![
            (
                "VideoCodec".into(),
                match self.video {
                    VOut::Copy => "copy",
                    VOut::H264 => "h264",
                }
                .into(),
            ),
            ("AudioCodec".into(), self.audio.name().into()),
            ("VideoBitrate".into(), self.video_bitrate.to_string()),
            ("AudioBitrate".into(), self.audio_bitrate.to_string()),
            (
                "TranscodingMaxAudioChannels".into(),
                self.channels.to_string(),
            ),
            ("SegmentContainer".into(), self.seg.ext().into()),
        ];
        if let Some(a) = self.audio_index {
            v.push(("AudioStreamIndex".into(), a.to_string()));
        }
        if let Some(s) = self.burn_sub {
            v.push(("SubtitleStreamIndex".into(), s.to_string()));
            v.push(("SubtitleMethod".into(), "Encode".into()));
        }
        if let Some(w) = self.max_width {
            v.push(("MaxWidth".into(), w.to_string()));
        }
        if let Some(h) = self.max_height {
            v.push(("MaxHeight".into(), h.to_string()));
        }
        v
    }

    /// The plan of a transcode URL; `None` for anything out of range or unknown (nothing of the query reaches ffmpeg but these numbers and enums).
    pub fn parse(q: &Query) -> Option<Self> {
        let n = |k: &str, lo: u32, hi: u32| -> Option<Option<u32>> {
            match q.get(k) {
                None => Some(None),
                Some(v) => v
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|x| (lo..=hi).contains(x))
                    .map(Some),
            }
        };
        let burn = q
            .get("SubtitleMethod")
            .is_some_and(|m| m.eq_ignore_ascii_case("Encode"));
        Some(Self {
            video: match q.get("VideoCodec")? {
                v if v.eq_ignore_ascii_case("copy") => VOut::Copy,
                v if v.eq_ignore_ascii_case("h264") => VOut::H264,
                _ => return None,
            },
            audio: AOut::parse(q.get("AudioCodec")?)?,
            audio_index: n("AudioStreamIndex", 0, 999)?,
            burn_sub: if burn {
                n("SubtitleStreamIndex", 0, 999)?
            } else {
                None
            },
            max_width: n("MaxWidth", 16, 8192)?,
            max_height: n("MaxHeight", 16, 8192)?,
            video_bitrate: n("VideoBitrate", 64_000, 400_000_000)??,
            audio_bitrate: n("AudioBitrate", 8_000, 2_000_000)??,
            channels: n("TranscodingMaxAudioChannels", 1, 8)??,
            seg: match q.get("SegmentContainer")? {
                s if s.eq_ignore_ascii_case("ts") => Seg::Ts,
                s if s.eq_ignore_ascii_case("mp4") => Seg::Mp4,
                _ => return None,
            },
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Decision {
    pub direct_play: bool,
    pub direct_stream: bool,
    pub plan: Option<Plan>,
    pub reasons: Vec<&'static str>,
    pub audio: Option<u32>,
    pub sub: Option<u32>,
}

impl Media {
    pub fn video(&self) -> Option<&Stream> {
        self.streams.iter().find(|s| s.kind == Kind::Video)
    }
    pub fn stream(&self, i: u32) -> Option<&Stream> {
        self.streams.iter().find(|s| s.index == i)
    }
    /// The audio track to play: the asked one if it is audio, else the default, else the first.
    pub fn audio(&self, want: Option<u32>) -> Option<&Stream> {
        let audio = || self.streams.iter().filter(|s| s.kind == Kind::Audio);
        want.and_then(|i| audio().find(|s| s.index == i))
            .or_else(|| audio().find(|s| s.default))
            .or_else(|| audio().next())
    }
    pub fn default_sub(&self) -> Option<&Stream> {
        self.streams
            .iter()
            .filter(|s| s.kind == Kind::Subtitle)
            .find(|s| s.forced || s.default)
    }
}

fn add_reason(r: &mut Vec<&'static str>, x: &'static str) {
    if !r.contains(&x) {
        r.push(x);
    }
}

/// Fit `w`x`h` into `mw`x`mh` keeping the aspect, even sizes.
pub fn fit(w: u32, h: u32, mw: Option<u32>, mh: Option<u32>) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (w, h);
    }
    let mut s = 1.0f64;
    if let Some(mw) = mw.filter(|m| *m < w) {
        s = s.min(f64::from(mw) / f64::from(w));
    }
    if let Some(mh) = mh.filter(|m| *m < h) {
        s = s.min(f64::from(mh) / f64::from(h));
    }
    let even = |x: f64| ((x / 2.0).round() as u32 * 2).max(2);
    if s >= 1.0 {
        (w, h)
    } else {
        (even(f64::from(w) * s), even(f64::from(h) * s))
    }
}

/// DirectPlay / DirectStream / Transcode for `m` and the client's wishes. `can_transcode`: ffmpeg is there and transcoding is on.
pub fn decide(m: &Media, w: &Want, can_transcode: bool) -> Decision {
    let p = &w.profile;
    let v = m.video();
    let a = m.audio(w.audio);
    let first_audio = m.streams.iter().find(|s| s.kind == Kind::Audio);
    let sub = w
        .sub
        .and_then(|i| m.stream(i))
        .filter(|s| s.kind == Kind::Subtitle);
    let facts = Facts {
        v,
        a,
        secondary_audio: a.is_some() && a.map(|x| x.index) != first_audio.map(|x| x.index),
        bitrate: m.bitrate,
    };
    let mut d = Decision {
        audio: a.map(|a| a.index),
        sub: sub.map(|s| s.index),
        ..Default::default()
    };
    // No profile (an older client, the desktop app, a GET): the file as it is, as a server's default profile does.
    if p.is_null() || v.is_none() {
        d.direct_play = w.direct_play;
        d.direct_stream = w.direct_stream;
        return d;
    }
    let v = v.expect("checked");
    let typ = "Video";
    // --- direct play
    let mut reasons: Vec<&'static str> = vec![];
    let dps: Vec<&Value> = p["DirectPlayProfiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| {
            d["Type"]
                .as_str()
                .is_some_and(|t| t.eq_ignore_ascii_case(typ))
        })
        .collect();
    let container_match: Vec<&&Value> = dps
        .iter()
        .filter(|d| container_ok(&csv(&d["Container"]), &m.container))
        .collect();
    if container_match.is_empty() {
        add_reason(&mut reasons, "ContainerNotSupported");
    } else {
        let vmatch: Vec<&&&Value> = container_match
            .iter()
            .filter(|d| has(&csv(&d["VideoCodec"]), &v.codec))
            .collect();
        if vmatch.is_empty() {
            add_reason(&mut reasons, "VideoCodecNotSupported");
        } else if let Some(a) = a
            && !vmatch.iter().any(|d| has(&csv(&d["AudioCodec"]), &a.codec))
        {
            add_reason(&mut reasons, "AudioCodecNotSupported");
        }
    }
    if let Err(r) = codec_conditions(p, "Video", &v.codec, &m.container, &facts) {
        add_reason(&mut reasons, r);
    }
    if let Some(a) = a
        && let Err(r) = codec_conditions(p, "VideoAudio", &a.codec, &m.container, &facts)
    {
        add_reason(&mut reasons, r);
    }
    if let Some(max) = w.max_bitrate
        && m.bitrate > max
    {
        add_reason(&mut reasons, "ContainerBitrateExceedsLimit");
    }
    if let Some(s) = sub
        && sub_method(p, s, true) == SubMethod::Encode
    {
        add_reason(&mut reasons, "SubtitleCodecNotSupported");
    }
    let compatible = reasons.is_empty();
    d.direct_play = compatible && w.direct_play;
    d.direct_stream = compatible && w.direct_stream;
    d.reasons = reasons;
    if compatible || !w.transcoding || !can_transcode {
        return d;
    }
    // --- transcode: the first HLS video profile, else the first video profile (served as HLS anyway).
    let tps: Vec<&Value> = p["TranscodingProfiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            t["Type"]
                .as_str()
                .is_some_and(|x| x.eq_ignore_ascii_case(typ))
        })
        .collect();
    let tp = tps
        .iter()
        .find(|t| {
            t["Protocol"]
                .as_str()
                .is_some_and(|x| x.eq_ignore_ascii_case("hls"))
        })
        .or(tps.first())
        .copied()
        .cloned()
        .unwrap_or_else(|| json!({"Container": "ts", "VideoCodec": "h264", "AudioCodec": "aac"}));
    let seg = if matches!(
        tp["Container"]
            .as_str()
            .map(str::to_ascii_lowercase)
            .as_deref(),
        Some("mp4" | "fmp4" | "m4s")
    ) {
        Seg::Mp4
    } else {
        Seg::Ts
    };
    let tvc = csv(&tp["VideoCodec"]);
    let tac = csv(&tp["AudioCodec"]);
    let max_ch = w
        .max_channels
        .or_else(|| num(&tp["MaxAudioChannels"]).map(|c| c as u32))
        .unwrap_or(2)
        .clamp(1, 8);
    let burn = sub.filter(|s| sub_method(p, s, false) == SubMethod::Encode);
    let total = w
        .max_bitrate
        .unwrap_or(if m.bitrate > 0 { m.bitrate } else { 20_000_000 })
        .clamp(500_000, 400_000_000);
    // Video copy: the client decodes this codec in that segment container and nothing has to change in the picture.
    let seg_carries = match seg {
        Seg::Ts => matches!(v.codec.as_str(), "h264" | "hevc" | "mpeg2video"),
        Seg::Mp4 => matches!(v.codec.as_str(), "h264" | "hevc" | "av1" | "vp9"),
    };
    let ts_container = seg.ext();
    let video_copy = w.video_copy
        && burn.is_none()
        && seg_carries
        && tvc.contains(&v.codec)
        && codec_conditions(p, "Video", &v.codec, ts_container, &facts).is_ok()
        && w.max_bitrate.is_none_or(|mb| m.bitrate <= mb);
    let (audio, channels, audio_bitrate) = match a {
        None => (AOut::Aac, 2, 128_000),
        Some(a) => {
            let carries = match seg {
                Seg::Ts => matches!(a.codec.as_str(), "aac" | "mp3" | "ac3" | "eac3"),
                Seg::Mp4 => matches!(
                    a.codec.as_str(),
                    "aac" | "mp3" | "ac3" | "eac3" | "opus" | "flac" | "alac"
                ),
            };
            if w.audio_copy
                && carries
                && tac.contains(&a.codec)
                && a.channels <= max_ch
                && codec_conditions(p, "VideoAudio", &a.codec, ts_container, &facts).is_ok()
            {
                (
                    AOut::Copy,
                    a.channels.max(1),
                    a.bitrate.clamp(64_000, 1_500_000) as u32,
                )
            } else {
                let out = [
                    AOut::Aac,
                    AOut::Mp3,
                    AOut::Ac3,
                    AOut::Eac3,
                    AOut::Opus,
                    AOut::Flac,
                ]
                .into_iter()
                .filter(|o| seg == Seg::Mp4 || !matches!(o, AOut::Opus | AOut::Flac))
                .find(|o| tac.iter().any(|c| c == o.name()))
                .unwrap_or(AOut::Aac);
                let ch = a.channels.clamp(1, max_ch);
                let ch =
                    if matches!(out, AOut::Aac | AOut::Mp3 | AOut::Opus) && ch > 2 && max_ch < 6 {
                        2
                    } else if out == AOut::Mp3 {
                        ch.min(2)
                    } else {
                        ch
                    };
                let br = if ch > 2 { 384_000 } else { 192_000 };
                (out, ch, br)
            }
        }
    };
    let (video, max_width, max_height, video_bitrate) = if video_copy {
        (VOut::Copy, None, None, (total as u32).max(64_000))
    } else {
        let vb = total.saturating_sub(u64::from(audio_bitrate)).max(400_000);
        // An AV1/HEVC source needs more bits as H.264; past twice its rate nothing improves.
        let vb = if v.bitrate > 0 || m.bitrate > 0 {
            vb.min(
                (if v.bitrate > 0 { v.bitrate } else { m.bitrate })
                    .saturating_mul(2)
                    .max(1_000_000),
            )
        } else {
            vb
        };
        let cap_h = match vb {
            b if b < 1_500_000 => Some(480),
            b if b < 4_000_000 => Some(720),
            b if b < 10_000_000 => Some(1080),
            _ => None,
        };
        // The client's own limits for H.264 (`Width`/`Height` conditions).
        let lim = |name: &str| -> Option<u32> {
            p["CodecProfiles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|cp| {
                    cp["Type"].as_str() == Some("Video") && has(&csv(&cp["Codec"]), "h264")
                })
                .flat_map(|cp| cp["Conditions"].as_array().into_iter().flatten())
                .filter(|c| {
                    c["Property"].as_str() == Some(name)
                        && c["Condition"].as_str() == Some("LessThanEqual")
                })
                .filter_map(|c| num(&c["Value"]).map(|x| x as u32))
                .min()
        };
        let mh = [cap_h, lim("Height")].into_iter().flatten().min();
        let mw = lim("Width");
        let (fw, fh) = fit(v.width, v.height, mw, mh);
        let changed = (fw, fh) != (v.width, v.height);
        (
            VOut::H264,
            changed.then_some(fw),
            changed.then_some(fh),
            vb.min(400_000_000) as u32,
        )
    };
    d.plan = Some(Plan {
        video,
        audio,
        audio_index: a.map(|a| a.index),
        burn_sub: burn.map(|s| s.index),
        max_width,
        max_height,
        video_bitrate,
        audio_bitrate: audio_bitrate.clamp(8_000, 2_000_000),
        channels: channels.clamp(1, 8),
        seg,
    });
    d
}

// ---------------------------------------------------------------- the media source

/// The `MediaSource` of a local file for `PlaybackInfo` (ids and URLs still to be set by the caller: [`add_urls`]).
pub fn source_json(member: &str, name: &str, m: &Media, d: &Decision, p: &Value) -> Value {
    let mut streams = streams_json(m);
    for s in &mut streams {
        if s["Type"] == "Subtitle"
            && let Some(st) = s["Index"].as_u64().and_then(|i| m.stream(i as u32))
        {
            let method = if d
                .plan
                .as_ref()
                .is_some_and(|pl| pl.burn_sub == Some(st.index))
            {
                SubMethod::Encode
            } else {
                sub_method(p, st, d.direct_play || d.direct_stream)
            };
            s["DeliveryMethod"] = format!("{method:?}").into();
        }
    }
    let mut s = json!({
        "Id": member, "Protocol": "File", "Container": m.container, "Size": m.size, "Name": name,
        "IsRemote": false, "Type": "Default", "ReadAtNativeFramerate": false,
        "IsInfiniteStream": false, "RequiresOpening": false, "RequiresClosing": false, "RequiresLooping": false,
        "SupportsProbing": true, "IgnoreDts": false, "IgnoreIndex": false, "GenPtsInput": false,
        "SupportsDirectPlay": d.direct_play, "SupportsDirectStream": d.direct_stream,
        "SupportsTranscoding": d.plan.is_some(),
        "MediaStreams": streams, "MediaAttachments": [], "Formats": [], "RequiredHttpHeaders": {},
    });
    if m.bitrate > 0 {
        s["Bitrate"] = m.bitrate.into();
    }
    if m.duration > 0.0 {
        s["RunTimeTicks"] = ((m.duration * TICKS as f64) as i64).into();
    }
    if let Some(a) = d.audio {
        s["DefaultAudioStreamIndex"] = a.into();
    }
    s["DefaultSubtitleStreamIndex"] = d
        .sub
        .or(m.default_sub().map(|x| x.index))
        .map_or(-1, i64::from)
        .into();
    if !d.reasons.is_empty() && !d.direct_play {
        s["TranscodeReasons"] = json!(d.reasons);
    }
    s
}

/// What [`add_urls`] needs to build a URL a client can call.
pub struct Urls<'a> {
    pub item: Gid,
    /// The gateway id of the media source.
    pub msid: &'a str,
    pub play_session: &'a str,
    pub device_id: &'a str,
    pub token: Option<&'a str>,
}

fn qs(pairs: &[(String, String)]) -> String {
    crate::lists::encode_query(pairs)
}

/// `TranscodingUrl` (and its protocol fields) and each text subtitle's `DeliveryUrl`, with gateway ids and the client's own token.
pub fn add_urls(s: &mut Value, m: &Media, d: &Decision, p: &Value, u: &Urls) {
    let tok: Vec<(String, String)> = u
        .token
        .map(|t| ("ApiKey".to_string(), t.to_string()))
        .into_iter()
        .collect();
    if let Some(plan) = &d.plan {
        let mut pairs = vec![
            ("DeviceId".to_string(), u.device_id.to_string()),
            ("MediaSourceId".into(), u.msid.into()),
            ("PlaySessionId".into(), u.play_session.into()),
        ];
        pairs.extend(plan.pairs());
        if !d.reasons.is_empty() {
            pairs.push(("TranscodeReasons".into(), d.reasons.join(",")));
        }
        pairs.extend(tok.clone());
        s["TranscodingUrl"] =
            format!("/videos/{}/master.m3u8?{}", u.item.dashed(), qs(&pairs)).into();
        s["TranscodingSubProtocol"] = "hls".into();
        s["TranscodingContainer"] = plan.seg.ext().into();
    }
    for st in s["MediaStreams"].as_array_mut().into_iter().flatten() {
        if st["DeliveryMethod"] != "External" {
            continue;
        }
        let Some(x) = st["Index"].as_u64().and_then(|i| m.stream(i as u32)) else {
            continue;
        };
        let q = if tok.is_empty() {
            String::new()
        } else {
            format!("?{}", qs(&tok))
        };
        st["DeliveryUrl"] = format!(
            "/Videos/{}/{}/Subtitles/{}/0/Stream.{}{q}",
            u.item,
            u.msid,
            x.index,
            sub_format(p, x)
        )
        .into();
        st["IsExternalUrl"] = false.into();
    }
}

// ---------------------------------------------------------------- ffmpeg arguments

/// Niceness of every ffmpeg transcode.
const NICE: libc::c_int = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tonemap {
    Zscale,
    Placebo,
    /// No tone-mapping filter in this ffmpeg: a plain conversion (washed out, but it plays).
    Plain,
}

/// Everything one ffmpeg run needs; every field is typed or comes from the index.
pub struct Spec<'a> {
    pub input: &'a Path,
    pub media: &'a Media,
    pub plan: &'a Plan,
    pub hw: HwAccel,
    pub tonemap: Tonemap,
    pub render_node: Option<&'a Path>,
    pub start: u32,
    pub dir: &'a Path,
    /// ffmpeg's `-threads` (input and output) and `-filter_threads`.
    pub threads: u32,
}

fn tonemap_chain(t: Tonemap) -> &'static str {
    match t {
        Tonemap::Zscale => {
            "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv"
        }
        Tonemap::Placebo => {
            "libplacebo=tonemapping=auto:colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv"
        }
        Tonemap::Plain => "null",
    }
}

/// The ffmpeg command line (without the program) for one run starting at segment `start`.
pub fn args(s: &Spec) -> Vec<OsString> {
    fn add<S: AsRef<std::ffi::OsStr>>(a: &mut Vec<OsString>, xs: impl IntoIterator<Item = S>) {
        a.extend(xs.into_iter().map(|x| x.as_ref().to_owned()));
    }
    let mut a: Vec<OsString> = vec![];
    add(
        &mut a,
        ["-hide_banner", "-nostdin", "-loglevel", "error", "-y"],
    );
    let threads = s.threads.max(1).to_string();
    add(&mut a, ["-filter_threads", &threads]);
    let plan = s.plan;
    let encode = plan.video == VOut::H264;
    if encode {
        match s.hw {
            HwAccel::Vaapi => {
                let node = s.render_node.unwrap_or(Path::new("/dev/dri/renderD128"));
                add(&mut a, [OsString::from("-vaapi_device"), node.into()]);
            }
            HwAccel::Qsv => add(
                &mut a,
                ["-init_hw_device", "qsv=hw", "-filter_hw_device", "hw"],
            ),
            _ => {}
        }
    }
    let t = f64::from(s.start * SEG);
    if s.start > 0 {
        add(&mut a, ["-ss".to_string(), format!("{t}")]);
    }
    add(&mut a, ["-threads", &threads]);
    add(&mut a, [OsString::from("-i"), file_arg(s.input)]);
    // Timestamps stay those of the file, so a restarted run continues the same timeline.
    add(
        &mut a,
        [
            "-copyts",
            "-start_at_zero",
            "-avoid_negative_ts",
            "disabled",
            "-map_metadata",
            "-1",
            "-map_chapters",
            "-1",
        ],
    );
    let v = s.media.video();
    let vidx = v.map_or(0, |v| v.index);
    if encode {
        let v = v.cloned().unwrap_or_default();
        let (w, h) = fit(v.width, v.height, plan.max_width, plan.max_height);
        let mut pre: Vec<String> = vec![];
        if v.is_hdr() {
            pre.push(tonemap_chain(s.tonemap).into());
        }
        let mut post: Vec<String> = vec![];
        if (w, h) != (v.width, v.height) && w > 0 {
            post.push(format!("scale={w}:{h}"));
        }
        post.push(
            match s.hw {
                HwAccel::Vaapi => "format=nv12,hwupload",
                HwAccel::Qsv => "format=nv12",
                _ => "format=yuv420p",
            }
            .into(),
        );
        let burn = plan
            .burn_sub
            .and_then(|i| s.media.stream(i))
            .filter(|x| x.external.is_none() && x.kind == Kind::Subtitle);
        match burn {
            Some(sub) => {
                let pre = if pre.is_empty() {
                    "null".to_string()
                } else {
                    pre.join(",")
                };
                add(
                    &mut a,
                    [
                        "-filter_complex".to_string(),
                        format!(
                            "[0:{vidx}]{pre}[b];[b][0:{}]overlay=eof_action=pass,{}[v]",
                            sub.index,
                            post.join(",")
                        ),
                        "-map".into(),
                        "[v]".into(),
                    ],
                );
            }
            None => {
                pre.extend(post);
                add(
                    &mut a,
                    [
                        "-map".to_string(),
                        format!("0:{vidx}"),
                        "-vf".into(),
                        pre.join(","),
                    ],
                );
            }
        }
        let enc = match s.hw {
            HwAccel::None => "libx264",
            HwAccel::Vaapi => "h264_vaapi",
            HwAccel::Nvenc => "h264_nvenc",
            HwAccel::Qsv => "h264_qsv",
        };
        add(&mut a, ["-c:v", enc, "-threads", &threads]);
        match s.hw {
            HwAccel::None => add(
                &mut a,
                [
                    "-preset",
                    "veryfast",
                    "-profile:v",
                    "high",
                    "-sc_threshold",
                    "0",
                ],
            ),
            HwAccel::Nvenc => add(&mut a, ["-preset", "p4", "-profile:v", "high"]),
            _ => {}
        }
        let vb = plan.video_bitrate;
        add(
            &mut a,
            [
                "-b:v".to_string(),
                vb.to_string(),
                "-maxrate".into(),
                vb.to_string(),
                "-bufsize".into(),
                (u64::from(vb) * 2).to_string(),
                // A key frame at every segment boundary of the file's timeline.
                "-force_key_frames".into(),
                format!("expr:gte(t,{t}+n_forced*{SEG})"),
            ],
        );
    } else {
        add(
            &mut a,
            [
                "-map".to_string(),
                format!("0:{vidx}"),
                "-c:v".into(),
                "copy".into(),
            ],
        );
        if v.is_some_and(|v| v.codec == "hevc") && plan.seg == Seg::Mp4 {
            add(&mut a, ["-tag:v", "hvc1"]);
        }
    }
    if let Some(au) = s.media.audio(plan.audio_index) {
        add(
            &mut a,
            [
                "-map".to_string(),
                format!("0:{}", au.index),
                "-c:a".into(),
                plan.audio.encoder().into(),
            ],
        );
        if plan.audio != AOut::Copy {
            add(
                &mut a,
                [
                    "-ac".to_string(),
                    plan.channels.to_string(),
                    "-b:a".into(),
                    plan.audio_bitrate.to_string(),
                ],
            );
        }
    }
    let ext = plan.seg.ext();
    add(
        &mut a,
        [
            "-sn",
            "-max_muxing_queue_size",
            "2048",
            "-f",
            "hls",
            "-hls_time",
            "6",
            "-hls_list_size",
            "0",
            "-hls_flags",
            "temp_file",
            "-hls_segment_type",
            if plan.seg == Seg::Mp4 {
                "fmp4"
            } else {
                "mpegts"
            },
        ],
    );
    add(&mut a, ["-start_number".to_string(), s.start.to_string()]);
    if plan.seg == Seg::Mp4 {
        add(
            &mut a,
            [
                "-hls_fmp4_init_filename".to_string(),
                format!("init{}.mp4", s.start),
            ],
        );
    }
    // The cache path may hold a `%`: the segment pattern doubles it.
    let mut pat = OsString::from(s.dir.as_os_str().to_string_lossy().replace('%', "%%"));
    pat.push(format!("/%d.{ext}"));
    add(&mut a, [OsString::from("-hls_segment_filename"), pat]);
    a.push(s.dir.join(format!("run{}.m3u8", s.start)).into_os_string());
    a
}

// ---------------------------------------------------------------- jobs

#[derive(Default)]
struct Run {
    child: Option<tokio::process::Child>,
    pid: Option<u32>,
    start: u32,
    done: BTreeSet<u32>,
    hw: HwAccel,
    paused: bool,
    /// `Some(success)` once the current run ended.
    finished: Option<bool>,
    /// The init segment of the first run that produced a media segment.
    init: Option<PathBuf>,
}

impl Run {
    fn max_done(&self) -> Option<u32> {
        self.done.range(self.start..).next_back().copied()
    }

    /// Read what the current run has finished (a segment is listed in ffmpeg's playlist only once complete) and whether it ended.
    fn refresh(&mut self, dir: &Path) {
        // Exit status first: a run seen ended has its playlist complete by the read below.
        if let Some(c) = &mut self.child
            && let Ok(Some(status)) = c.try_wait()
        {
            self.finished = Some(status.success());
            self.child = None;
            self.pid = None;
            self.paused = false;
        }
        if let Ok(text) = std::fs::read_to_string(dir.join(format!("run{}.m3u8", self.start))) {
            for l in text.lines().filter(|l| !l.starts_with('#')) {
                let name = l.rsplit('/').next().unwrap_or(l);
                if let Some(n) = name.split('.').next().and_then(|n| n.parse::<u32>().ok()) {
                    self.done.insert(n);
                }
            }
            if self.init.is_none() && self.done.range(self.start..).next().is_some() {
                let p = dir.join(format!("init{}.mp4", self.start));
                if p.exists() {
                    self.init = Some(p);
                }
            }
        }
    }

    fn signal(&mut self, stop: bool) {
        #[cfg(unix)]
        if let Some(pid) = self.pid
            && self.paused != stop
            && let Some(c) = &mut self.child
            && matches!(c.try_wait(), Ok(None))
        {
            // Our own child, still running (not yet reaped, so the pid is still its own).
            unsafe {
                libc::kill(pid as i32, if stop { libc::SIGSTOP } else { libc::SIGCONT });
            }
            self.paused = stop;
        }
    }

    async fn kill(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(5), c.wait()).await;
        }
        self.pid = None;
        self.paused = false;
    }
}

pub struct Job {
    key: String,
    token_id: String,
    play_session: String,
    dir: PathBuf,
    input: PathBuf,
    media: Arc<Media>,
    plan: Plan,
    threads: u32,
    run: tokio::sync::Mutex<Run>,
    /// Last request: when, and which segment.
    seen: Mutex<(Instant, u32)>,
}

impl Job {
    fn touch(&self, n: Option<u32>) {
        let mut s = self.seen.lock().unwrap();
        s.0 = Instant::now();
        if let Some(n) = n {
            s.1 = n;
        }
    }

    fn spawn(&self, r: &mut Run, start: u32, hw: HwAccel) -> bool {
        let Some(t) = tools() else { return false };
        let spec = Spec {
            input: &self.input,
            media: &self.media,
            plan: &self.plan,
            hw,
            tonemap: t.tonemapper(),
            render_node: t.render_node.as_deref(),
            start,
            dir: &self.dir,
            threads: self.threads,
        };
        let log = std::fs::File::create(self.dir.join("ffmpeg.log"))
            .map(std::process::Stdio::from)
            .unwrap_or_else(|_| std::process::Stdio::null());
        let mut cmd = tokio::process::Command::new(&t.ffmpeg);
        // Below the server and everything else on the machine: playback of other clients and the desktop stay responsive.
        #[cfg(unix)]
        // SAFETY: setpriority is async-signal-safe and touches only the child about to exec.
        unsafe {
            cmd.pre_exec(|| {
                libc::setpriority(libc::PRIO_PROCESS, 0, NICE);
                Ok(())
            });
        }
        match cmd
            .args(args(&spec))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(log)
            .kill_on_drop(true)
            .spawn()
        {
            Ok(c) => {
                r.pid = c.id();
                r.child = Some(c);
                r.start = start;
                r.hw = hw;
                r.finished = None;
                r.paused = false;
                true
            }
            Err(e) => {
                crate::glog!("transcode: ffmpeg did not start ({})", e.kind());
                false
            }
        }
    }

    async fn restart(&self, r: &mut Run, start: u32, jobs: &Jobs, settings: &Settings) -> bool {
        r.kill().await;
        let want = if jobs.hw_broken.load(Ordering::Relaxed) {
            HwAccel::None
        } else {
            tools().map_or(HwAccel::None, |t| t.hw(settings.hwaccel))
        };
        self.spawn(r, start, want)
    }

    /// The file of segment `n` (`None`: the fMP4 init segment) once it is complete, running or restarting ffmpeg as needed.
    async fn segment(
        &self,
        n: Option<u32>,
        jobs: &Jobs,
        settings: &Settings,
    ) -> Result<PathBuf, &'static str> {
        self.touch(n);
        let deadline = Instant::now() + WAIT;
        let ext = self.plan.seg.ext();
        loop {
            {
                let mut r = self.run.lock().await;
                r.refresh(&self.dir);
                match n {
                    Some(n) if r.done.contains(&n) => {
                        return Ok(self.dir.join(format!("{n}.{ext}")));
                    }
                    None if r.init.is_some() => return Ok(r.init.clone().expect("checked")),
                    _ => {}
                }
                let target = n.unwrap_or_else(|| self.seen.lock().unwrap().1);
                let running = r.child.is_some();
                match r.finished {
                    Some(false) if r.max_done().is_none() && r.hw != HwAccel::None => {
                        crate::glog!("transcode: the hardware encoder failed, using software");
                        jobs.hw_broken.store(true, Ordering::Relaxed);
                        let start = r.start;
                        if !self.restart(&mut r, start, jobs, settings).await {
                            return Err("ffmpeg did not start");
                        }
                        continue;
                    }
                    Some(false)
                        if target >= r.start && r.max_done().is_none_or(|m| target <= m + 1) =>
                    {
                        crate::glog!(
                            "transcode: ffmpeg failed (see ffmpeg.log in the transcode cache)"
                        );
                        return Err("ffmpeg failed");
                    }
                    // A run that ended well wrote everything from its start: nothing more to come.
                    Some(true) if target >= r.start && n.is_some() => {
                        return Err("no such segment");
                    }
                    _ => {}
                }
                let near = running
                    && target >= r.start
                    && target <= r.max_done().map_or(r.start, |m| m + 1) + AHEAD;
                if !near {
                    if !self.restart(&mut r, target, jobs, settings).await {
                        return Err("ffmpeg did not start");
                    }
                } else if r.paused {
                    r.signal(false);
                }
            }
            if Instant::now() > deadline {
                return Err("timed out");
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn shutdown(&self) {
        self.run.lock().await.kill().await;
        let _ = tokio::fs::remove_dir_all(&self.dir).await;
    }
}

/// Running transcodes (`state.ext::<Jobs>()`).
#[derive(Default)]
pub struct Jobs {
    map: Mutex<HashMap<String, Arc<Job>>>,
    reaper: AtomicBool,
    cleaned: AtomicBool,
    hw_broken: AtomicBool,
}

impl Jobs {
    /// Process ids of the running ffmpeg children (tests check they are gone after a stop).
    pub fn pids(&self) -> Vec<u32> {
        self.map
            .lock()
            .unwrap()
            .values()
            .filter_map(|j| j.run.try_lock().ok().and_then(|r| r.pid))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.map.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn take(&self, f: impl Fn(&Job) -> bool) -> Vec<Arc<Job>> {
        let mut m = self.map.lock().unwrap();
        let keys: Vec<String> = m
            .iter()
            .filter(|(_, j)| f(j))
            .map(|(k, _)| k.clone())
            .collect();
        keys.iter().filter_map(|k| m.remove(k)).collect()
    }
}

/// Stop the transcodes of a token (of one play session when given) and remove their files.
pub async fn stop(st: &crate::state::State, token_id: &str, play_session: Option<&str>) {
    let jobs = st.ext::<Jobs>();
    let gone = jobs.take(|j| {
        j.token_id == token_id && play_session.is_none_or(|p| p.is_empty() || p == j.play_session)
    });
    for j in gone {
        j.shutdown().await;
    }
}

/// Stop every transcode (shutdown).
pub async fn stop_all(st: &crate::state::State) {
    for j in st.ext::<Jobs>().take(|_| true) {
        j.shutdown().await;
    }
}

fn dir_size(d: &Path) -> u64 {
    std::fs::read_dir(d)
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

/// Every 2 s: stop idle jobs, pause ffmpeg far ahead of its client (resume when it catches up), keep the cache under its cap by deleting segments the client is past.
fn reaper(st: crate::state::State) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let jobs = st.ext::<Jobs>();
            if st.is_stopped() {
                stop_all(&st).await;
                jobs.reaper.store(false, Ordering::Relaxed);
                return;
            }
            for j in jobs.take(|j| j.seen.lock().unwrap().0.elapsed() > IDLE) {
                j.shutdown().await;
            }
            let list: Vec<Arc<Job>> = jobs.map.lock().unwrap().values().cloned().collect();
            for j in &list {
                let at = j.seen.lock().unwrap().1;
                if let Ok(mut r) = j.run.try_lock() {
                    r.refresh(&j.dir);
                    let ahead = r.max_done().map_or(0, |m| m.saturating_sub(at));
                    if ahead > PAUSE_AT {
                        r.signal(true);
                    } else if ahead < RESUME_AT {
                        r.signal(false);
                    }
                }
            }
            let settings = st.cfg().transcode.clone();
            let root = settings.root();
            let cap = settings.cache_mb.saturating_mul(1 << 20);
            if dir_size(&root) <= cap {
                continue;
            }
            let mut by_age = list.clone();
            by_age.sort_by_key(|j| j.seen.lock().unwrap().0);
            for j in by_age {
                let at = j.seen.lock().unwrap().1;
                if let Ok(mut r) = j.run.try_lock() {
                    let old: Vec<u32> = r.done.range(..at.saturating_sub(2)).copied().collect();
                    for n in old {
                        let _ =
                            std::fs::remove_file(j.dir.join(format!("{n}.{}", j.plan.seg.ext())));
                        r.done.remove(&n);
                    }
                }
                if dir_size(&root) <= cap {
                    break;
                }
            }
        }
    });
}

fn safe_id(s: Option<&str>) -> String {
    s.filter(|s| {
        !s.is_empty()
            && s.len() <= 64
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
    .unwrap_or("none")
    .to_string()
}

fn key_of(token: &str, play_session: &str, member: &str, plan: &Plan) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for part in [token, play_session, member, &qs(&plan.pairs())] {
        h.update(part.as_bytes());
        h.update([0]);
    }
    h.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The job for this request, created (within the limits) if needed.
async fn job(
    st: &crate::state::State,
    token_id: &str,
    play_session: &str,
    member: &str,
    input: &Path,
    media: Arc<Media>,
    plan: Plan,
) -> Result<Arc<Job>, (u16, &'static str)> {
    let settings = st.cfg().transcode.clone();
    let jobs = st.ext::<Jobs>();
    let key = key_of(token_id, play_session, member, &plan);
    if let Some(j) = jobs.map.lock().unwrap().get(&key) {
        return Ok(j.clone());
    }
    let root = settings.root();
    if !jobs.cleaned.swap(true, Ordering::Relaxed) {
        // Leftovers of an earlier process: only our own job directories (16 hex digits) and the subtitle cache.
        for e in std::fs::read_dir(&root).into_iter().flatten().flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if (n.len() == 16 && n.chars().all(|c| c.is_ascii_hexdigit())) || n == "subs" {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    // Room: a token's oldest job gives way first; past the global cap a new transcode is refused.
    let mine: Vec<Arc<Job>> = {
        let m = jobs.map.lock().unwrap();
        let mut v: Vec<Arc<Job>> = m
            .values()
            .filter(|j| j.token_id == token_id)
            .cloned()
            .collect();
        v.sort_by_key(|j| j.seen.lock().unwrap().0);
        v
    };
    if mine.len() >= PER_TOKEN {
        let k = mine[0].key.clone();
        for j in jobs.take(|j| j.key == k) {
            j.shutdown().await;
        }
    }
    if jobs.len() >= settings.max_transcodes.max(1) as usize {
        return Err((503, "too many transcodes running"));
    }
    let dir = root.join(&key);
    crate::config::private_dir(&dir).map_err(|_| (500, "transcode cache not writable"))?;
    let j = Arc::new(Job {
        key: key.clone(),
        token_id: token_id.into(),
        play_session: play_session.into(),
        dir,
        input: input.to_path_buf(),
        media,
        plan,
        threads: settings.threads(),
        run: Default::default(),
        seen: Mutex::new((Instant::now(), 0)),
    });
    let j = jobs.map.lock().unwrap().entry(key).or_insert(j).clone();
    if !jobs.reaper.swap(true, Ordering::Relaxed) {
        reaper(st.clone());
    }
    Ok(j)
}

// ---------------------------------------------------------------- routes

use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

fn err(code: u16, msg: &'static str) -> Response {
    (
        StatusCode::from_u16(code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        msg,
    )
        .into_response()
}

/// The checked path, the library's downloaded subtitles and the probe of a local item. Blocking work off the runtime.
pub async fn resolve(
    st: &crate::state::State,
    src: SourceId,
    member: &str,
) -> Option<(PathBuf, Arc<Media>)> {
    let path = crate::stream::local_path(st, src, member).await?;
    let (st2, m, p) = (st.clone(), member.to_string(), path.clone());
    let media = tokio::task::spawn_blocking(move || {
        let extra = match crate::local_dto::parse_member(&m) {
            Some(crate::local_dto::Target::File(_, lid)) => {
                crate::local_dto::with_lib(&st2, src, |lib| lib.subtitles(lid)).unwrap_or_default()
            }
            _ => vec![],
        };
        local_media(&p, extra)
    })
    .await
    .ok()??;
    Some((path, media))
}

/// HLS and subtitle routes of a local item: `/Videos/{id}/master.m3u8`, `main.m3u8`, `hls1/{playlist}/{segment}`, `{msid}/Subtitles/{index}[/{ticks}]/Stream.{fmt}`.
pub async fn local_route(
    st: &crate::state::State,
    ctx: Option<&AuthCtx>,
    src: SourceId,
    member: &str,
    uri: &Uri,
    headers: &HeaderMap,
) -> Response {
    if let Some(r) = crate::trickplay::local(st, src, member, uri, headers).await {
        return r;
    }
    let segs: Vec<&str> = uri.path().split('/').collect();
    let lower: Vec<String> = segs.iter().map(|s| s.to_ascii_lowercase()).collect();
    if lower.len() > 5 && lower[4] == "subtitles" {
        let Ok(index) = segs[5].parse::<u32>() else {
            return err(404, "");
        };
        let fmt = lower
            .last()
            .and_then(|l| l.strip_prefix("stream."))
            .unwrap_or("")
            .to_string();
        return subtitle(st, src, member, index, &fmt).await;
    }
    if tools().is_none() || !st.cfg().transcode.enabled {
        return err(503, "transcoding needs ffmpeg on the server");
    }
    let q = Query::parse(uri.query());
    let Some(plan) = Plan::parse(&q) else {
        return err(400, "bad transcode parameters");
    };
    let Some((path, media)) = resolve(st, src, member).await else {
        return err(404, "");
    };
    let token = crate::items::client_token(headers, uri);
    let last = lower.last().cloned().unwrap_or_default();
    // Relative URLs keep the parameters (typed, re-encoded) and the client's own token.
    let mut pairs = vec![
        ("DeviceId".to_string(), safe_id(q.get("DeviceId"))),
        ("MediaSourceId".into(), safe_id(q.get("MediaSourceId"))),
        ("PlaySessionId".into(), safe_id(q.get("PlaySessionId"))),
    ];
    pairs.extend(plan.pairs());
    if let Some(t) = token
        .as_deref()
        .filter(|_| q.get("ApiKey").or(q.get("api_key")).is_some())
    {
        pairs.push(("ApiKey".into(), t.into()));
    }
    let query = qs(&pairs);
    let segments = (media.duration / f64::from(SEG)).ceil().max(1.0) as u32;
    if media.duration <= 0.0 {
        return err(404, "unknown duration");
    }
    let m3u8 = |body: String| {
        (
            [
                (header::CONTENT_TYPE, "application/vnd.apple.mpegurl"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            body,
        )
            .into_response()
    };
    match last.as_str() {
        "master.m3u8" => {
            let v = media.video();
            let (w, h) = v.map_or((0, 0), |v| {
                fit(v.width, v.height, plan.max_width, plan.max_height)
            });
            let bw = u64::from(plan.video_bitrate) + u64::from(plan.audio_bitrate);
            let mut inf = format!("#EXT-X-STREAM-INF:BANDWIDTH={bw},AVERAGE-BANDWIDTH={bw}");
            if w > 0 {
                inf.push_str(&format!(",RESOLUTION={w}x{h}"));
            }
            let acodec = match plan.audio {
                AOut::Aac => Some("mp4a.40.2"),
                AOut::Mp3 => Some("mp4a.40.34"),
                AOut::Ac3 => Some("ac-3"),
                AOut::Eac3 => Some("ec-3"),
                AOut::Opus => Some("Opus"),
                AOut::Flac => Some("fLaC"),
                AOut::Copy => None,
            };
            if let (VOut::H264, Some(ac)) = (plan.video, acodec) {
                inf.push_str(&format!(",CODECS=\"avc1.640028,{ac}\""));
            }
            m3u8(format!("#EXTM3U\n{inf}\nmain.m3u8?{query}\n"))
        }
        "main.m3u8" => {
            let ext = plan.seg.ext();
            let mut out = format!(
                "#EXTM3U\n#EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-VERSION:{}\n#EXT-X-TARGETDURATION:{SEG}\n#EXT-X-MEDIA-SEQUENCE:0\n",
                if plan.seg == Seg::Mp4 { 7 } else { 3 }
            );
            if plan.seg == Seg::Mp4 {
                out.push_str(&format!("#EXT-X-MAP:URI=\"hls1/main/-1.mp4?{query}\"\n"));
            }
            for n in 0..segments {
                let len = (media.duration - f64::from(n * SEG)).min(f64::from(SEG));
                out.push_str(&format!(
                    "#EXTINF:{len:.6}, nodesc\nhls1/main/{n}.{ext}?{query}\n"
                ));
            }
            out.push_str("#EXT-X-ENDLIST\n");
            m3u8(out)
        }
        name if lower.len() > 5 && lower[3] == "hls1" => {
            let ext = plan.seg.ext();
            let Some(n) = name
                .strip_suffix(&format!(".{ext}"))
                .and_then(|n| n.parse::<i64>().ok())
                .filter(|n| *n >= -1 && *n < i64::from(segments))
            else {
                return err(404, "");
            };
            if n == -1 && plan.seg != Seg::Mp4 {
                return err(404, "");
            }
            let token_id = ctx.map_or("", |c| c.token_id.as_str());
            let ps = safe_id(q.get("PlaySessionId"));
            let j = match job(st, token_id, &ps, member, &path, media, plan).await {
                Ok(j) => j,
                Err((c, m)) => return err(c, m),
            };
            let settings = st.cfg().transcode.clone();
            let jobs = st.ext::<Jobs>();
            match j
                .segment((n >= 0).then_some(n as u32), &jobs, &settings)
                .await
            {
                Ok(p) => crate::stream::serve_file(&p, &HeaderMap::new(), true).await,
                Err("no such segment") => err(404, ""),
                Err(m) => err(500, m),
            }
        }
        _ => err(404, ""),
    }
}

/// WebVTT cues as Jellyfin's subtitle track events (`Id`, `Text` with `\n` line breaks, start and end in ticks).
fn vtt_events(vtt: &str) -> Vec<Value> {
    fn ticks(t: &str) -> Option<i64> {
        let (hms, ms) = t.split_once('.')?;
        let secs = hms
            .split(':')
            .try_fold(0i64, |a, p| p.parse::<i64>().ok().map(|n| a * 60 + n))?;
        Some((secs * 1000 + ms.parse::<i64>().ok()?) * 10_000)
    }
    let vtt = vtt.replace("\r\n", "\n");
    let mut out = vec![];
    for block in vtt.split("\n\n") {
        let mut lines = block.lines().skip_while(|l| !l.contains("-->"));
        let Some((a, b)) = lines.next().and_then(|l| l.split_once("-->")) else {
            continue;
        };
        let end = b.split_whitespace().next().unwrap_or("");
        let (Some(a), Some(b)) = (ticks(a.trim()), ticks(end)) else {
            continue;
        };
        out.push(json!({
            "Id": (out.len() + 1).to_string(),
            "Text": lines.collect::<Vec<_>>().join("\n"),
            "StartPositionTicks": a,
            "EndPositionTicks": b,
        }));
    }
    out
}

/// A text subtitle as `vtt`, `srt` or `ass`/`ssa`: a sidecar in that format as it is, anything else converted by ffmpeg once and kept in the cache.
async fn subtitle(
    st: &crate::state::State,
    src: SourceId,
    member: &str,
    index: u32,
    fmt: &str,
) -> Response {
    if fmt == "js" {
        // jellyfin-web's own subtitle renderer asks for `Stream.js`: the WebVTT cues as Jellyfin's `TrackEvents` JSON.
        let r = Box::pin(subtitle(st, src, member, index, "vtt")).await;
        if !r.status().is_success() {
            return r;
        }
        let Ok(b) = axum::body::to_bytes(r.into_body(), 16 << 20).await else {
            return err(500, "subtitle too large");
        };
        return axum::Json(json!({"TrackEvents": vtt_events(&String::from_utf8_lossy(&b))}))
            .into_response();
    }
    let (enc, mux, ctype) = match fmt {
        "vtt" => ("webvtt", "webvtt", "text/vtt; charset=utf-8"),
        "srt" => ("srt", "srt", "application/x-subrip; charset=utf-8"),
        "ass" | "ssa" => ("ass", "ass", "text/x-ssa; charset=utf-8"),
        _ => return err(404, ""),
    };
    let Some((path, media)) = resolve(st, src, member).await else {
        return err(404, "");
    };
    let Some(s) = media.stream(index).filter(|s| s.is_text_sub()) else {
        return err(404, "");
    };
    let typed = |mut r: Response| {
        if r.status().is_success() {
            r.headers_mut().insert(
                header::CONTENT_TYPE,
                header::HeaderValue::from_static(ctype),
            );
        }
        r
    };
    fn own_fmt(e: &str) -> &str {
        match e {
            "subrip" => "srt",
            "webvtt" => "vtt",
            x => x,
        }
    }
    if let Some(ext) = &s.external
        && own_fmt(&s.codec) == fmt
    {
        return typed(crate::stream::serve_file(ext, &HeaderMap::new(), true).await);
    }
    let Some(t) = tools() else {
        return err(503, "subtitle conversion needs ffmpeg on the server");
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
    let dir = st.cfg().transcode.root().join("subs");
    let out = dir.join(format!("{key}.{fmt}"));
    if !out.exists() {
        if crate::config::private_dir(&dir).is_err() {
            return err(500, "transcode cache not writable");
        }
        let tmp = dir.join(format!("{key}.tmp.{fmt}"));
        let run = tokio::process::Command::new(&t.ffmpeg)
            .args(["-hide_banner", "-nostdin", "-loglevel", "error", "-y", "-i"])
            .arg(file_arg(&input))
            .args(["-map", &map, "-c:s", enc, "-f", mux])
            .arg(&tmp)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .status();
        match tokio::time::timeout(SUB_TIMEOUT, run).await {
            Ok(Ok(s)) if s.success() => {
                if std::fs::rename(&tmp, &out).is_err() {
                    return err(500, "subtitle conversion failed");
                }
            }
            _ => {
                let _ = std::fs::remove_file(&tmp);
                return err(500, "subtitle conversion failed");
            }
        }
    }
    typed(crate::stream::serve_file(&out, &HeaderMap::new(), true).await)
}

#[cfg(test)]
mod tests;
