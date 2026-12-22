//! Resizing of local pictures for the Images API (`maxWidth`, `maxHeight`, `width`, `height`, `fillWidth`, `fillHeight`, `quality`, `format`, `tag`), so a phone or a TV does not receive a 4000 px poster.
//! Behaviour follows the public Images API description, no code is taken from Jellyfin. Never upscales, keeps the aspect ratio; a fill box crops the centre. Decoding is pure Rust (`image`, jpeg/png/webp only: docs/DECISIONS.md), bounded by an input size and a pixel cap; anything that cannot be decoded is served as the original file.
//! Resized variants are kept in `image-cache/` of the gateway's data directory (size-capped LRU, `[gateway] image_cache_mb`); the media folders are only read.
use crate::lists::Query;
use crate::state::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use image::codecs::{jpeg::JpegEncoder, png::PngEncoder, webp::WebPEncoder};
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, ImageReader};
use nocturne_core::imgcache::{DiskCache, name_for};
use std::io::Cursor;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Decompression-bomb guards: a bigger file or a picture with more pixels is served as it is.
const MAX_INPUT: u64 = 48 << 20;
const MAX_PIXELS: u64 = 64_000_000;
const TRIM_EVERY: Duration = Duration::from_secs(3600);
/// Decodes at once (a 64 MP picture needs a few hundred MB).
static RENDERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fmt {
    Jpeg,
    Png,
    Webp,
}

impl Fmt {
    fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            "webp" => Some(Self::Webp),
            _ => None,
        }
    }

    fn mime(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Webp => "image/webp",
        }
    }

    fn of(f: ImageFormat) -> Option<Self> {
        match f {
            ImageFormat::Jpeg => Some(Self::Jpeg),
            ImageFormat::Png => Some(Self::Png),
            ImageFormat::WebP => Some(Self::Webp),
            _ => None,
        }
    }
}

/// What the request asks for; 0 and unparsable values count as absent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Params {
    pub max_w: Option<u32>,
    pub max_h: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fill_w: Option<u32>,
    pub fill_h: Option<u32>,
    pub quality: Option<u8>,
    pub format: Option<Fmt>,
}

fn num(v: Option<&str>) -> Option<u32> {
    v.and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|n| *n > 0)
}

impl Params {
    /// The query, with the long route's path segments (`.../{tag}/{format}/{maxWidth}/{maxHeight}/...`, `tail` starts at the tag) as a fallback.
    pub fn parse(q: &Query, tail: &[&str]) -> Self {
        let g = |k: &str| q.get(k).filter(|v| !v.is_empty());
        Self {
            max_w: num(g("maxWidth").or(tail.get(2).copied())),
            max_h: num(g("maxHeight").or(tail.get(3).copied())),
            width: num(g("width")),
            height: num(g("height")),
            fill_w: num(g("fillWidth")),
            fill_h: num(g("fillHeight")),
            quality: num(g("quality")).map(|n| n.min(100) as u8),
            format: g("format").or(tail.get(1).copied()).and_then(Fmt::parse),
        }
    }

    fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The part of the cache key: every field in a fixed spelling.
    fn key(&self) -> String {
        format!("{self:?}")
    }
}

/// Where the result comes from: `crop` (x, y, w, h) of the source, scaled to `out`.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub crop: (u32, u32, u32, u32),
    pub out: (u32, u32),
}

fn scaled(n: u32, num: u64, den: u64) -> u32 {
    ((u64::from(n) * num + den / 2) / den).max(1) as u32
}

/// The box maths. Both fill sizes: the largest centred crop of that aspect, then the box size (smaller when the source is). Otherwise the picture is fitted into the tightest of `width`/`maxWidth`/`fillWidth` and likewise for the height. Never larger than the source.
pub fn plan(sw: u32, sh: u32, p: &Params) -> Plan {
    let full = (0, 0, sw, sh);
    let pick = |a: [Option<u32>; 3]| a.into_iter().flatten().min();
    if let (Some(fw), Some(fh)) = (p.fill_w, p.fill_h) {
        let (cw, ch) = if u64::from(sw) * u64::from(fh) > u64::from(sh) * u64::from(fw) {
            (scaled(sh, fw.into(), fh.into()).min(sw), sh)
        } else {
            (sw, scaled(sw, fh.into(), fw.into()).min(sh))
        };
        let out = if fw <= cw && fh <= ch {
            (fw, fh)
        } else {
            let k = (u64::from(cw) * u64::from(fh)).min(u64::from(ch) * u64::from(fw));
            let d = u64::from(fw) * u64::from(fh);
            // k/d is min(cw/fw, ch/fh): the factor that makes the box fit the crop.
            (scaled(fw, k, d).min(cw), scaled(fh, k, d).min(ch))
        };
        return Plan {
            crop: ((sw - cw) / 2, (sh - ch) / 2, cw, ch),
            out,
        };
    }
    let lw = pick([p.width, p.max_w, p.fill_w]);
    let lh = pick([p.height, p.max_h, p.fill_h]);
    let (mut ow, mut oh) = (sw, sh);
    // Scale by the tighter of the two ratios, in integers.
    let (mut num_, mut den) = (1u64, 1u64);
    for (limit, side) in [(lw, sw), (lh, sh)] {
        if let Some(l) = limit
            && l < side
            && u64::from(l) * den < u64::from(side) * num_
        {
            (num_, den) = (l.into(), side.into());
        }
    }
    if num_ < den {
        ow = scaled(sw, num_, den);
        oh = scaled(sh, num_, den);
    }
    Plan {
        crop: full,
        out: (ow, oh),
    }
}

/// What a request resolves to.
enum Out {
    Original,
    Image(Fmt, Vec<u8>),
}

/// Decode, crop, scale, encode. Blocking. `Original` when nothing asked for changes the picture, or when it cannot be handled.
fn render(path: &Path, p: &Params) -> Out {
    render_inner(path, p).unwrap_or(Out::Original)
}

fn render_inner(path: &Path, p: &Params) -> Option<Out> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_INPUT {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let reader = ImageReader::new(Cursor::new(&bytes[..]))
        .with_guessed_format()
        .ok()?;
    let src = Fmt::of(reader.format()?)?;
    let (sw, sh) = reader.into_dimensions().ok()?;
    if u64::from(sw) * u64::from(sh) > MAX_PIXELS || sw == 0 || sh == 0 {
        return None;
    }
    let pl = plan(sw, sh, p);
    let target = p
        .format
        .unwrap_or(if src == Fmt::Png { Fmt::Png } else { Fmt::Jpeg });
    let same = pl.crop == (0, 0, sw, sh) && pl.out == (sw, sh);
    if same && target == src && p.quality.is_none() {
        return Some(Out::Original);
    }
    let mut img = ImageReader::new(Cursor::new(&bytes[..]))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    if pl.crop != (0, 0, sw, sh) {
        let (x, y, w, h) = pl.crop;
        img = img.crop_imm(x, y, w, h);
    }
    if pl.out != (img.width(), img.height()) {
        img = img.resize_exact(pl.out.0, pl.out.1, FilterType::CatmullRom);
    }
    let mut buf = Vec::new();
    match target {
        Fmt::Jpeg => DynamicImage::ImageRgb8(img.to_rgb8())
            .write_with_encoder(JpegEncoder::new_with_quality(
                &mut buf,
                p.quality.unwrap_or(90).max(1),
            ))
            .ok()?,
        Fmt::Png => img.write_with_encoder(PngEncoder::new(&mut buf)).ok()?,
        // ponytail: the pure-Rust WebP encoder is lossless only, so `quality` does not apply and files are large; a lossy encoder would add a C library.
        Fmt::Webp => DynamicImage::ImageRgba8(img.to_rgba8())
            .write_with_encoder(WebPEncoder::new_lossless(&mut buf))
            .ok()?,
    }
    Some(Out::Image(target, buf))
}

/// `{path, mtime, size}` identity of a file plus the request: the cache key and the ETag.
fn key(path: &Path, size: u64, mtime_ns: u128, p: &Params) -> String {
    format!("{}|{size}|{mtime_ns}|{}", path.display(), p.key())
}

#[derive(Default)]
pub struct Cache(Mutex<Option<(u32, Arc<DiskCache>, Instant)>>);

/// The resized-picture cache at the configured cap (`None` when it is 0); trimmed when opened and at most once an hour after.
fn cache(st: &State) -> Option<Arc<DiskCache>> {
    let mb = st.cfg().gw.image_cache_mb;
    let ext = st.ext::<Cache>();
    let mut g = ext.0.lock().unwrap();
    if mb == 0 {
        *g = None;
        return None;
    }
    if g.as_ref().is_none_or(|(m, _, _)| *m != mb) {
        let c = Arc::new(DiskCache::open(
            st.paths.data.join("image-cache"),
            u64::from(mb) << 20,
        ));
        c.trim();
        *g = Some((mb, c, Instant::now()));
    }
    let (_, c, at) = g.as_mut()?;
    if at.elapsed() > TRIM_EVERY {
        c.trim();
        *at = Instant::now();
    }
    Some(c.clone())
}

/// A cached variant is `content-type`, a newline, the bytes; an empty entry says "the original file".
fn pack(f: Fmt, body: &[u8]) -> Vec<u8> {
    let mut v = f.mime().as_bytes().to_vec();
    v.push(b'\n');
    v.extend_from_slice(body);
    v
}

fn headers(r: &mut Response, etag: &str, immutable: bool) {
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(etag) {
        h.insert(header::ETAG, v);
    }
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if immutable {
            "public, max-age=31536000, immutable"
        } else {
            "public, max-age=3600"
        }),
    );
}

fn matches(h: &HeaderMap, etag: &str) -> bool {
    h.get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .any(|t| t.trim().trim_start_matches("W/") == etag)
        })
}

/// Answer a request for the local picture `path`. `tail` is the route after the image type and index (tag, format, sizes), `expected_tag` the tag the item's DTO carries: only a request that quotes it may be cached for good, so a replaced picture under an unchanged tag is still revalidated.
pub async fn serve(
    st: &State,
    req: &HeaderMap,
    path: &Path,
    q: &Query,
    tail: &[&str],
    expected_tag: &str,
) -> Response {
    let p = Params::parse(q, tail);
    let Ok(meta) = tokio::fs::metadata(path).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    let ckey = key(path, meta.len(), mtime, &p);
    let etag = format!("\"{}\"", &name_for(&ckey)[..16]);
    let tag = q.get("tag").or(tail.first().copied()).unwrap_or("");
    // "local" is the constant tag of sidecar pictures and says nothing about their content.
    let immutable = !tag.is_empty() && tag == expected_tag && tag != "local";
    if matches(req, &etag) {
        let mut r = StatusCode::NOT_MODIFIED.into_response();
        headers(&mut r, &etag, immutable);
        return r;
    }
    let orig = |mut r: Response| {
        if r.status() == StatusCode::OK {
            headers(&mut r, &etag, immutable);
        }
        r
    };
    if p.is_empty() {
        return orig(crate::stream::serve_file(path, req, false).await);
    }
    let disk = cache(st);
    let mut out = None;
    if let Some(b) = disk.as_ref().and_then(|d| d.get(&ckey)) {
        out = match b.iter().position(|c| *c == b'\n') {
            _ if b.is_empty() => Some(Out::Original),
            Some(i) => Some(Out::Image(
                Fmt::parse(
                    std::str::from_utf8(&b[..i])
                        .unwrap_or("")
                        .trim_start_matches("image/"),
                )
                .unwrap_or(Fmt::Jpeg),
                b[i + 1..].to_vec(),
            )),
            None => None,
        };
    }
    let out = match out {
        Some(o) => o,
        None => {
            let Ok(_permit) = RENDERS.acquire().await else {
                return StatusCode::SERVICE_UNAVAILABLE.into_response();
            };
            let (path2, p2) = (path.to_path_buf(), p);
            let o = tokio::task::spawn_blocking(move || render(&path2, &p2))
                .await
                .unwrap_or(Out::Original);
            if let Some(d) = &disk {
                match &o {
                    Out::Original => d.put(&ckey, b""),
                    Out::Image(f, b) => d.put(&ckey, &pack(*f, b)),
                }
            }
            o
        }
    };
    match out {
        Out::Original => orig(crate::stream::serve_file(path, req, false).await),
        Out::Image(f, body) => {
            let mut r = Response::new(axum::body::Body::from(body));
            r.headers_mut()
                .insert(header::CONTENT_TYPE, HeaderValue::from_static(f.mime()));
            headers(&mut r, &etag, immutable);
            r
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p() -> Params {
        Params::default()
    }

    #[test]
    fn no_params_is_untouched() {
        assert_eq!(plan(2000, 3000, &p()).out, (2000, 3000));
        assert!(p().is_empty());
    }

    #[test]
    fn max_box_keeps_aspect_and_never_upscales() {
        let mw = |n| Params {
            max_w: Some(n),
            ..p()
        };
        assert_eq!(plan(2000, 3000, &mw(200)).out, (200, 300));
        assert_eq!(plan(2000, 3000, &mw(5000)).out, (2000, 3000));
        let both = Params {
            max_w: Some(1000),
            max_h: Some(300),
            ..p()
        };
        assert_eq!(plan(2000, 3000, &both).out, (200, 300));
        let h = Params {
            max_h: Some(150),
            ..p()
        };
        assert_eq!(plan(2000, 3000, &h).out, (100, 150));
    }

    #[test]
    fn width_and_height_fit_inside() {
        let a = Params {
            width: Some(400),
            ..p()
        };
        assert_eq!(plan(1600, 900, &a).out, (400, 225));
        let b = Params {
            width: Some(400),
            height: Some(100),
            ..p()
        };
        assert_eq!(plan(1600, 900, &b).out, (178, 100));
        let tighter = Params {
            width: Some(400),
            max_w: Some(300),
            ..p()
        };
        assert_eq!(plan(1600, 900, &tighter).out, (300, 169));
    }

    #[test]
    fn fill_crops_the_centre() {
        let f = Params {
            fill_w: Some(300),
            fill_h: Some(300),
            ..p()
        };
        let pl = plan(1600, 900, &f);
        assert_eq!(pl.crop, (350, 0, 900, 900));
        assert_eq!(pl.out, (300, 300));
        let tall = plan(900, 1600, &f);
        assert_eq!(tall.crop, (0, 350, 900, 900));
        // The box is larger than the source: the box shrinks, aspect kept, no upscale.
        let big = Params {
            fill_w: Some(2000),
            fill_h: Some(1000),
            ..p()
        };
        let pl = plan(1000, 1000, &big);
        assert_eq!(pl.crop, (0, 250, 1000, 500));
        assert_eq!(pl.out, (1000, 500));
        // One fill side behaves like a bound.
        let one = Params {
            fill_w: Some(100),
            ..p()
        };
        assert_eq!(plan(400, 200, &one).out, (100, 50));
    }

    #[test]
    fn parameters_come_from_query_then_path() {
        let q = Query::parse(Some("MaxWidth=300&quality=250&format=WebP&fillHeight=0"));
        let a = Params::parse(&q, &[]);
        assert_eq!(
            (a.max_w, a.quality, a.format, a.fill_h),
            (Some(300), Some(100), Some(Fmt::Webp), None)
        );
        let b = Params::parse(&Query::parse(None), &["tag", "png", "200", "0", "0", "0"]);
        assert_eq!(
            (b.format, b.max_w, b.max_h),
            (Some(Fmt::Png), Some(200), None)
        );
        let c = Params::parse(&Query::parse(Some("format=bmp")), &[]);
        assert_eq!(c.format, None);
    }

    #[test]
    fn cache_key_changes_with_file_and_params() {
        let a = key(Path::new("/m/p.jpg"), 10, 5, &p());
        assert_eq!(a, key(Path::new("/m/p.jpg"), 10, 5, &p()));
        assert_ne!(a, key(Path::new("/m/p.jpg"), 11, 5, &p()));
        assert_ne!(a, key(Path::new("/m/p.jpg"), 10, 6, &p()));
        let w = Params {
            max_w: Some(1),
            ..p()
        };
        assert_ne!(a, key(Path::new("/m/p.jpg"), 10, 5, &w));
    }

    fn sample(w: u32, h: u32, f: ImageFormat) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 90])
        });
        let mut b = Cursor::new(Vec::new());
        DynamicImage::ImageRgb8(img).write_to(&mut b, f).unwrap();
        b.into_inner()
    }

    #[test]
    fn render_resizes_converts_and_falls_back() {
        let d = tempfile::tempdir().unwrap();
        let jpg = d.path().join("a.jpg");
        std::fs::write(&jpg, sample(400, 600, ImageFormat::Jpeg)).unwrap();
        let Out::Image(f, b) = render(
            &jpg,
            &Params {
                max_w: Some(100),
                ..p()
            },
        ) else {
            panic!("resized")
        };
        assert_eq!(f, Fmt::Jpeg);
        assert_eq!(
            image::load_from_memory(&b).unwrap().dimensions_tuple(),
            (100, 150)
        );
        // No-op request keeps the file; a format change re-encodes.
        assert!(matches!(
            render(
                &jpg,
                &Params {
                    max_w: Some(900),
                    ..p()
                }
            ),
            Out::Original
        ));
        let Out::Image(f, b) = render(
            &jpg,
            &Params {
                format: Some(Fmt::Png),
                ..p()
            },
        ) else {
            panic!("png")
        };
        assert_eq!(f, Fmt::Png);
        assert_eq!(image::guess_format(&b).unwrap(), ImageFormat::Png);
        let Out::Image(_, b) = render(
            &jpg,
            &Params {
                format: Some(Fmt::Webp),
                max_w: Some(50),
                ..p()
            },
        ) else {
            panic!("webp")
        };
        assert_eq!(image::guess_format(&b).unwrap(), ImageFormat::WebP);
        // Corrupt and unknown content: the original.
        let bad = d.path().join("b.jpg");
        std::fs::write(&bad, b"not a picture").unwrap();
        assert!(matches!(
            render(
                &bad,
                &Params {
                    max_w: Some(10),
                    ..p()
                }
            ),
            Out::Original
        ));
        assert!(matches!(
            render(
                &d.path().join("none.jpg"),
                &Params {
                    max_w: Some(10),
                    ..p()
                }
            ),
            Out::Original
        ));
    }

    trait Dims {
        fn dimensions_tuple(&self) -> (u32, u32);
    }
    impl Dims for DynamicImage {
        fn dimensions_tuple(&self) -> (u32, u32) {
            (self.width(), self.height())
        }
    }

    #[test]
    fn the_cache_evicts_the_least_recently_used() {
        let d = tempfile::tempdir().unwrap();
        let c = DiskCache::open(d.path().to_path_buf(), 25);
        c.put("a", &[0; 10]);
        std::thread::sleep(Duration::from_millis(30));
        c.put("b", &[0; 10]);
        std::thread::sleep(Duration::from_millis(30));
        assert!(c.get("a").is_some());
        std::thread::sleep(Duration::from_millis(30));
        c.put("c", &[0; 10]);
        assert!(c.get("b").is_none() && c.get("a").is_some() && c.get("c").is_some());
    }
}
