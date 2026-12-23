//! Parts of a local item's DTO that are things of their own (people, genres, studios, links) or cost something to make (blur hashes), for `local_dto.rs`.
use crate::idmap::{Member, key_local};
use crate::local_dto::{Ctx, SRC};
use nocturne_local::{Library, Meta, Person, ProviderIds};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::SystemTime;

/// Actors per title in a list (a detail answer has them all).
const LIST_CAST: usize = 15;

/// `[{Name, Id}]` with ids the id map can take back to the name (`<kind>:<src>:<name>`).
pub fn pairs(c: &Ctx, kind: &str, names: &[String]) -> Value {
    names
        .iter()
        .map(|n| json!({"Name": n, "Id": c.gid(&format!("{kind}:{}:{n}", c.src.0)).to_string()}))
        .collect()
}

/// Studios, then networks, without repeats.
pub fn studios(m: &Meta) -> Vec<String> {
    let mut seen = HashSet::new();
    m.studios
        .iter()
        .chain(&m.networks)
        .filter(|s| seen.insert(s.to_lowercase()))
        .cloned()
        .collect()
}

/// Jellyfin `People`: the `.nfo` cast (else the provider's), then directors and writers. `photos` remembers the sidecar pictures by name, for [`photo`].
pub fn people(
    c: &Ctx,
    online: &[Person],
    nfo: &Meta,
    photos: &Mutex<HashMap<String, Option<PathBuf>>>,
    full: bool,
) -> Value {
    let cap = if full { usize::MAX } else { LIST_CAST };
    let mut cast: Vec<(&str, &str, Option<&PathBuf>)> = nfo
        .cast
        .iter()
        .map(|p| (&*p.name, p.role.as_deref().unwrap_or(""), p.image.as_ref()))
        .collect();
    if cast.is_empty() {
        cast = online
            .iter()
            .map(|p| (&*p.name, p.role.as_deref().unwrap_or(""), None))
            .collect();
    }
    let mut out = vec![];
    let mut add = |name: &str, kind: &str, role: &str, image: Option<&PathBuf>| {
        let id = format!("cast:{}:{name}", c.src.0);
        let photo = online
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
            .and_then(|p| p.photo.as_ref());
        let member = |id: String| Member {
            source: SRC.into(),
            id,
        };
        let mut members = vec![member(id.clone())];
        {
            // Also remembered: no sidecar, so a request for a provider's photo does not search the library.
            let mut known = photos.lock().unwrap();
            if image.is_some() || !known.contains_key(name) {
                known.insert(name.into(), image.cloned());
            }
        }
        if let Some(f) = photo {
            members.push(member(format!("person:{}:{f}", c.src.0)));
        }
        let g = c.alias.get(c.ids.register(&key_local(&id), &members));
        let mut v = json!({"Name": name, "Id": g.to_string(), "Role": role, "Type": kind});
        if image.is_some() || photo.is_some() {
            v["PrimaryImageTag"] = "local".into();
        }
        out.push(v);
    };
    for (name, role, image) in cast.into_iter().take(cap) {
        add(name, "Actor", role, image);
    }
    for (kind, names) in [("Director", &nfo.directors), ("Writer", &nfo.writers)] {
        for n in names.iter().take(cap) {
            add(n, kind, "", None);
        }
    }
    out.into()
}

/// The sidecar picture of a cast member, by name. Remembered when a DTO names the person; after a restart the library is searched once.
pub fn photo(
    lib: &Library,
    photos: &Mutex<HashMap<String, Option<PathBuf>>>,
    name: &str,
) -> Option<PathBuf> {
    if let Some(p) = photos.lock().unwrap().get(name) {
        return p.clone();
    }
    // One table of every name's picture, made once per library, instead of a search of every film and episode per name.
    let found = lib.cast_photos().get(name).cloned();
    let mut known = photos.lock().unwrap();
    // A name comes from a client: the memory of the ones asked for is bounded.
    if known.len() >= 20_000 {
        known.clear();
    }
    known.insert(name.into(), found.clone());
    found
}

/// `CanDownload` for the signed-in account (`items::finish`): the DTO is built on a blocking thread, which does not know who asks.
pub fn apply_download_policy(dto: &mut Value) {
    if dto["CanDownload"] == true && crate::policy::current().is_some_and(|a| !a.download) {
        dto["CanDownload"] = false.into();
    }
}

/// Jellyfin `ExternalUrls`. `kind` is the DTO type; an id that is not plain letters and digits is ignored (it comes from a user's file and goes into a link).
pub fn external_urls(kind: &str, ids: &ProviderIds, extra: Option<&String>) -> Value {
    let ok = |s: &Option<String>| {
        s.clone()
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
    };
    let mut out = vec![];
    if let Some(i) = ok(&ids.imdb) {
        out.push(json!({"Name": "IMDb", "Url": format!("https://www.imdb.com/title/{i}")}));
    }
    let tmdb = match kind {
        "Movie" => Some("movie"),
        "Series" => Some("tv"),
        _ => None, // an episode's page needs the show's id
    };
    if let (Some(k), Some(i)) = (tmdb, ok(&ids.tmdb)) {
        out.push(
            json!({"Name": "TheMovieDb", "Url": format!("https://www.themoviedb.org/{k}/{i}")}),
        );
    }
    if let Some(i) = ok(&ids.tvdb) {
        let k = kind.to_ascii_lowercase();
        out.push(json!({"Name": "TheTVDB", "Url": format!("https://www.thetvdb.com/dereferrer/{k}/{i}")}));
    }
    if let Some(i) = ok(&extra.cloned()) {
        let k = if kind == "Episode" {
            "episodes"
        } else {
            "shows"
        };
        out.push(json!({"Name": "TVmaze", "Url": format!("https://www.tvmaze.com/{k}/{i}")}));
    }
    out.into()
}

/// An `.nfo` date (`YYYY`, `YYYY-MM`, `YYYY-MM-DD`) as the date-time clients parse; a day the month does not have becomes its last one.
pub fn date(s: &str) -> Option<String> {
    let mut p = s.split('-').map(|x| x.parse::<u32>().ok());
    let y = p.next()??;
    let m = p.next().flatten().unwrap_or(1).clamp(1, 12);
    let leap = y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    let last = match m {
        2 => 28 + u32::from(leap),
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let d = p.next().flatten().unwrap_or(1).clamp(1, last);
    (1..=9999)
        .contains(&y)
        .then(|| format!("{y:04}-{m:02}-{d:02}T00:00:00.0000000Z"))
}

// ---------------------------------------------------------------- blur hashes

type Stamp = Option<(u64, Option<SystemTime>)>;

enum Blur {
    Queued,
    Done(Stamp, Option<String>),
}

fn blurs() -> &'static Mutex<HashMap<PathBuf, Blur>> {
    static B: LazyLock<Mutex<HashMap<PathBuf, Blur>>> = LazyLock::new(Mutex::default);
    &B
}

fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.len(), m.modified().ok()))
}

/// Pictures waiting for their hash; a long list adds the rest on later requests.
const QUEUE: usize = 64;

fn queue() -> &'static SyncSender<PathBuf> {
    static Q: OnceLock<SyncSender<PathBuf>> = OnceLock::new();
    Q.get_or_init(|| {
        let (tx, rx) = sync_channel::<PathBuf>(QUEUE);
        std::thread::spawn(move || {
            for p in rx {
                let s = stamp(&p);
                let h = pixels(&p).map(|px| encode(&px, SIDE, SIDE));
                let mut done = blurs().lock().unwrap();
                done.insert(p, Blur::Done(s, h));
                // ponytail: the hashes of a very large library are forgotten (and made again when asked for) rather than kept without end.
                if done.len() > 100_000 {
                    done.retain(|_, b| matches!(b, Blur::Queued));
                }
            }
        });
        tx
    })
}

/// The blur hash of a picture if it is known; otherwise one background thread makes it (with ffmpeg) for the next request, so no answer waits. `check`: notice a changed file (a `stat`, for detail answers only).
/// ponytail: in memory only, so hashes are made again after a restart; keep them in a file if that ever shows.
pub fn blurhash(p: &Path, check: bool) -> Option<String> {
    crate::transcode::tools()?;
    let mut m = blurs().lock().unwrap();
    match m.get(p) {
        Some(Blur::Queued) => {
            WAITING.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        Some(Blur::Done(s, h)) if !check || *s == stamp(p) => return h.clone(),
        _ => {}
    }
    WAITING.fetch_add(1, Ordering::Relaxed);
    if queue().try_send(p.to_path_buf()).is_ok() {
        m.insert(p.to_path_buf(), Blur::Queued);
    }
    None
}

static WAITING: AtomicU64 = AtomicU64::new(0);

/// How often an answer went without a hash because it was not made yet. A list built while this moves will have more to say a moment later, so it is not kept long.
pub fn blurs_waiting() -> u64 {
    WAITING.load(Ordering::Relaxed)
}

/// Adds `ImageBlurHashes` (`{type: {tag: hash}}`) for the pictures whose hash is known.
pub fn blur_fields(m: &mut Map<String, Value>, pics: &[(&str, String, &Path)], check: bool) {
    let mut out = json!({});
    for (kind, tag, p) in pics {
        if out[kind].get(tag).is_none()
            && let Some(h) = blurhash(p, check)
        {
            out[kind][tag] = h.into();
        }
    }
    // Indexing above leaves a null for a type without a hash.
    if let Some(o) = out.as_object_mut() {
        o.retain(|_, v| v.is_object());
    }
    m.insert("ImageBlurHashes".into(), out);
}

const SIDE: usize = 32;

/// The picture scaled to `SIDE` x `SIDE`, RGB.
fn pixels(p: &Path) -> Option<Vec<u8>> {
    let mut input = OsString::from("file:");
    input.push(p);
    let out = Command::new(&crate::transcode::tools()?.ffmpeg)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin"])
        .args(["-threads", "1", "-protocol_whitelist", "file", "-i"])
        .arg(input)
        .args(["-frames:v", "1", "-vf"])
        .arg(format!("scale={SIDE}:{SIDE}"))
        .args(["-threads", "1", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.stdout.len() == SIDE * SIDE * 3).then_some(out.stdout)
}

/// BlurHash (https://blurha.sh) of RGB pixels with 4 x 3 components; `nocturne_core::blurhash` is the decoder.
fn encode(px: &[u8], w: usize, h: usize) -> String {
    const B83: &[u8; 83] =
        b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz#$%*+,-.:;=?@[]^_{|}~";
    const NX: usize = 4;
    const NY: usize = 3;
    let put = |s: &mut String, v: u32, len: u32| {
        for i in (0..len).rev() {
            s.push(B83[(v / 83u32.pow(i) % 83) as usize] as char);
        }
    };
    let linear = |v: u8| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let srgb = |v: f32| {
        let v = v.clamp(0.0, 1.0);
        let s = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0 + 0.5) as u32
    };
    let mut f = vec![];
    for j in 0..NY {
        for i in 0..NX {
            let norm = if i + j == 0 { 1.0 } else { 2.0 };
            let mut c = [0.0f32; 3];
            for (n, p) in px.as_chunks::<3>().0.iter().enumerate() {
                // Pixel centres: a flat picture then has no gradient at all.
                let (x, y) = ((n % w) as f32 + 0.5, (n / w) as f32 + 0.5);
                let b = (PI * i as f32 * x / w as f32).cos() * (PI * j as f32 * y / h as f32).cos();
                (0..3).for_each(|k| c[k] += b * linear(p[k]));
            }
            f.push(c.map(|v| v * norm / (w * h) as f32));
        }
    }
    let peak = f[1..].iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
    let qmax = ((peak * 166.0 - 0.5).floor()).clamp(0.0, 82.0) as u32;
    let max = (qmax + 1) as f32 / 166.0;
    let mut s = String::new();
    put(&mut s, ((NX - 1) + (NY - 1) * 9) as u32, 1);
    put(&mut s, qmax, 1);
    let dc = f[0].map(srgb);
    put(&mut s, (dc[0] << 16) + (dc[1] << 8) + dc[2], 4);
    for c in &f[1..] {
        let q = c.map(|v| {
            let v = v / max;
            (v.signum() * v.abs().sqrt() * 9.0 + 9.5)
                .floor()
                .clamp(0.0, 18.0) as u32
        });
        put(&mut s, q[0] * 361 + q[1] * 19 + q[2], 2);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blurhash_round_trips_through_the_decoder() {
        // Left half red, right half blue.
        let px: Vec<u8> = (0..32 * 32)
            .flat_map(|i| {
                if i % 32 < 16 {
                    [230, 20, 20]
                } else {
                    [20, 20, 230]
                }
            })
            .collect();
        let h = encode(&px, 32, 32);
        assert_eq!(h.len(), 28);
        let d = nocturne_core::blurhash::decode(&h, 8, 8).unwrap();
        let at = |x: usize| &d[(4 * 8 + x) * 4..][..3];
        assert!(at(0)[0] > 180 && at(0)[2] < 90, "{:?}", at(0));
        assert!(at(7)[2] > 180 && at(7)[0] < 90, "{:?}", at(7));
        let flat = nocturne_core::blurhash::decode(&encode(&[128; 32 * 32 * 3], 32, 32), 2, 2);
        assert!(flat.unwrap()[..3].iter().all(|v| (124..=132).contains(v)));
    }

    #[tokio::test]
    async fn download_follows_the_account() {
        let mut a = crate::policy::Account::full("a".into(), "a".into());
        a.download = false;
        let mut d = json!({"CanDownload": true});
        apply_download_policy(&mut d);
        assert_eq!(d["CanDownload"], true, "no account, no limit");
        crate::policy::scope(a, async { apply_download_policy(&mut d) }).await;
        assert_eq!(d["CanDownload"], false);
        let mut none = json!({"Name": "x"});
        apply_download_policy(&mut none);
        assert!(none.get("CanDownload").is_none());
    }

    #[test]
    fn dates_are_full_and_valid() {
        let d = |s| date(s).map(|x| x[..10].to_string());
        assert_eq!(date("2020").unwrap(), "2020-01-01T00:00:00.0000000Z");
        assert_eq!(d("2020-05").as_deref(), Some("2020-05-01"));
        assert_eq!(d("2021-02-31").as_deref(), Some("2021-02-28"));
        assert_eq!(d("2024-02-29").as_deref(), Some("2024-02-29"));
        assert_eq!(d(""), None);
    }

    #[test]
    fn links_only_from_plain_ids() {
        let ids = ProviderIds {
            imdb: Some("tt1".into()),
            tmdb: Some("5/../x".into()),
            tvdb: Some("7".into()),
        };
        let u = external_urls("Series", &ids, Some(&"9".into()));
        let u: Vec<&str> = u
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x["Url"].as_str().unwrap())
            .collect();
        assert_eq!(
            u,
            [
                "https://www.imdb.com/title/tt1",
                "https://www.thetvdb.com/dereferrer/series/7",
                "https://www.tvmaze.com/shows/9"
            ]
        );
    }
}
