//! Posters, backdrops and episode thumbnails of monitored titles for the dashboard (`GET /library/titles/{id}/poster|backdrop`). They come only from the library's own index (`online-art/` of its index directory) or from the library folder itself (a sidecar `poster.jpg`), read-only, canonical-path checked, image files only.
use crate::api::ApiErr;
use crate::scan::{index_dir, title_dir};
use crate::state::Shared;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use nocturne_arr_types::{Ids, MediaKind};
use nocturne_core::server::{Library, Title, Unit};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Largest picture served.
const MAX_BYTES: u64 = 16 << 20;

#[derive(Clone, Default)]
struct Art {
    poster: Option<PathBuf>,
    backdrop: Option<PathBuf>,
    about: About,
}

/// What the library's index knows about a title beyond its name (`.nfo` or online details), for its page on the dashboard.
#[derive(Clone, Debug, Default, serde::Serialize)]
pub struct About {
    pub plot: Option<String>,
    pub genres: Vec<String>,
    pub rating: Option<f32>,
    pub runtime_min: Option<u32>,
}

/// The artwork of one library's index by title folder and by provider id, rebuilt when the index files change.
#[derive(Default)]
struct Map {
    /// An episode file's thumbnail.
    by_file: HashMap<PathBuf, PathBuf>,
    by_dir: HashMap<PathBuf, Art>,
    by_id: HashMap<String, Art>,
}

/// By library id: the index files' newest mtime the map was built at, and the map.
type Maps = HashMap<u64, (Option<SystemTime>, Arc<Map>)>;

#[derive(Default)]
pub struct ArtCache(Mutex<Maps>);

fn id_keys(i: &Ids) -> Vec<String> {
    let mut k = vec![];
    k.extend(i.imdb.as_ref().map(|v| format!("imdb:{v}")));
    k.extend(i.tmdb.map(|v| format!("tmdb:{v}")));
    k.extend(i.tvdb.map(|v| format!("tvdb:{v}")));
    k
}

fn build(sh: &Shared, lib: &Library) -> Map {
    let mut m = Map::default();
    let Ok(l) = nocturne_local::Library::open(index_dir(sh, lib.id)) else {
        return m;
    };
    let mut files = HashMap::new();
    let mut put =
        |dir: PathBuf, ids: &nocturne_local::ProviderIds, a: &nocturne_local::Art, about: About| {
            let art = Art {
                poster: a.poster.clone(),
                backdrop: a.backdrop.clone(),
                about,
            };
            let keys = [
                ids.imdb.as_ref().map(|v| format!("imdb:{v}")),
                ids.tmdb.as_ref().map(|v| format!("tmdb:{v}")),
                ids.tvdb.as_ref().map(|v| format!("tvdb:{v}")),
            ];
            for k in keys.into_iter().flatten() {
                m.by_id.entry(k).or_insert_with(|| art.clone());
            }
            m.by_dir.entry(dir).or_insert(art);
        };
    match lib.kind {
        MediaKind::Movie => {
            for v in l.items(nocturne_local::Kind::Movie) {
                let about = About {
                    plot: v.plot,
                    genres: v.genres,
                    rating: v.rating,
                    runtime_min: v.runtime_min,
                };
                put(title_dir(&lib.root, &v.path, false), &v.ids, &v.art, about);
            }
        }
        MediaKind::Series => {
            for s in l.series() {
                let mut first = true;
                for n in &s.seasons {
                    for v in l.episodes(&s.show, *n) {
                        if let Some(p) = v.art.poster {
                            files.insert(v.path.clone(), p);
                        }
                        if first {
                            let about = About {
                                plot: s.plot.clone(),
                                genres: s.genres.clone(),
                                rating: s.rating,
                                runtime_min: None,
                            };
                            put(title_dir(&lib.root, &v.path, true), &s.ids, &s.art, about);
                            first = false;
                        }
                    }
                }
            }
        }
        MediaKind::Music | MediaKind::Book => {}
    }
    m.by_file = files;
    m
}

fn map(sh: &Shared, lib: &Library) -> Arc<Map> {
    let d = index_dir(sh, lib.id);
    let stamp = ["index.json", "online.json", "overrides.json", "thumbs.json"]
        .iter()
        .filter_map(|f| std::fs::metadata(d.join(f)).and_then(|m| m.modified()).ok())
        .max();
    let cache = sh.ext::<ArtCache>();
    if let Some((s, m)) = cache.0.lock().unwrap().get(&lib.id)
        && *s == stamp
    {
        return m.clone();
    }
    let m = Arc::new(build(sh, lib));
    cache.0.lock().unwrap().insert(lib.id, (stamp, m.clone()));
    m
}

/// `p`, canonical, if it is an image file of at most [`MAX_BYTES`] below the index's `online-art/` or the library folder.
fn safe(sh: &Shared, lib: &Library, p: &std::path::Path) -> Option<PathBuf> {
    let canon = std::fs::canonicalize(p).ok()?;
    let ok = |root: PathBuf| std::fs::canonicalize(root).is_ok_and(|r| canon.starts_with(r));
    let idx = index_dir(sh, lib.id);
    if !(ok(idx.join("online-art"))
        || ok(idx.join(nocturne_local::thumbs::DIR))
        || ok(lib.root.clone()))
    {
        return None;
    }
    mime(&canon)?;
    (std::fs::metadata(&canon).ok()?.len() <= MAX_BYTES).then_some(canon)
}

fn mime(p: &std::path::Path) -> Option<&'static str> {
    match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// Every index entry that belongs to title `id`: its folders' first, then its provider ids'.
fn entries(sh: &Shared, id: u64) -> Result<(Library, Vec<Art>), ApiErr> {
    let t = sh.db.get::<Title>(id)?.ok_or_else(ApiErr::not_found)?;
    let lib = sh
        .db
        .get::<Library>(t.library)?
        .ok_or_else(ApiErr::not_found)?;
    let m = map(sh, &lib);
    let series = t.kind == MediaKind::Series;
    let dirs = sh
        .db
        .all::<Unit>()?
        .into_iter()
        .filter(|u| u.title == id)
        .flat_map(|u| u.file.into_iter().flat_map(|f| f.paths))
        .map(|p| title_dir(&lib.root, &p, series));
    let found = dirs
        .filter_map(|d| m.by_dir.get(&d).cloned())
        .chain(
            id_keys(&t.ids)
                .iter()
                .filter_map(|k| m.by_id.get(k).cloned()),
        )
        .collect::<Vec<_>>();
    Ok((lib, found))
}

fn find(sh: &Shared, id: u64, backdrop: bool) -> Result<PathBuf, ApiErr> {
    let (lib, found) = entries(sh, id)?;
    found
        .into_iter()
        .find_map(|a| if backdrop { a.backdrop } else { a.poster })
        .and_then(|p| safe(sh, &lib, &p))
        .ok_or_else(ApiErr::not_found)
}

/// Plot, genres, rating and runtime of a title; empty when its library's index has none.
pub fn about(sh: &Shared, id: u64) -> About {
    let found = entries(sh, id).map(|e| e.1).unwrap_or_default();
    found.into_iter().next().unwrap_or_default().about
}

/// The thumbnail of one episode (a unit of a series): the provider's, else the one cut from the file.
fn find_thumb(sh: &Shared, id: u64, unit: u64) -> Result<PathBuf, ApiErr> {
    let t = sh.db.get::<Title>(id)?.ok_or_else(ApiErr::not_found)?;
    let lib = sh
        .db
        .get::<Library>(t.library)?
        .ok_or_else(ApiErr::not_found)?;
    let u = sh
        .db
        .get::<Unit>(unit)?
        .filter(|u| u.title == id)
        .ok_or_else(ApiErr::not_found)?;
    let m = map(sh, &lib);
    u.file
        .into_iter()
        .flat_map(|f| f.paths)
        .find_map(|p| m.by_file.get(&p).and_then(|a| safe(sh, &lib, a)))
        .ok_or_else(ApiErr::not_found)
}

enum Which {
    Poster,
    Backdrop,
    Thumb(u64),
}

async fn serve(sh: Shared, id: u64, headers: HeaderMap, which: Which) -> Result<Response, ApiErr> {
    let path = tokio::task::spawn_blocking(move || match which {
        Which::Poster => find(&sh, id, false),
        Which::Backdrop => find(&sh, id, true),
        Which::Thumb(u) => find_thumb(&sh, id, u),
    })
    .await
    .map_err(|e| ApiErr::bad(e.to_string()))??;
    let meta = std::fs::metadata(&path).map_err(|_| ApiErr::not_found())?;
    let secs = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let etag = format!("\"{:x}-{:x}\"", meta.len(), secs);
    let cache = (header::CACHE_CONTROL, "private, max-age=300");
    let tag = (header::ETAG, HeaderValue::from_str(&etag).expect("ascii"));
    if headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag || t.trim() == "*"))
    {
        return Ok((StatusCode::NOT_MODIFIED, [cache], [tag]).into_response());
    }
    let body = tokio::fs::read(&path)
        .await
        .map_err(|_| ApiErr::not_found())?;
    let ct = mime(&path).unwrap_or("application/octet-stream");
    Ok((
        [
            (header::CONTENT_TYPE, ct),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            cache,
        ],
        [tag],
        body,
    )
        .into_response())
}

pub async fn poster(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    headers: HeaderMap,
) -> Result<Response, ApiErr> {
    serve(sh, id, headers, Which::Poster).await
}

pub async fn backdrop(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    headers: HeaderMap,
) -> Result<Response, ApiErr> {
    serve(sh, id, headers, Which::Backdrop).await
}

pub async fn thumb(
    State(sh): State<Shared>,
    Path((id, unit)): Path<(u64, u64)>,
    headers: HeaderMap,
) -> Result<Response, ApiErr> {
    serve(sh, id, headers, Which::Thumb(unit)).await
}
