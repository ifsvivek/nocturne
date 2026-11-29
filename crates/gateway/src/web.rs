//! The Jellyfin web client. The official phone apps are a shell around it: they load `/web/` from the address they are given, so without it they never get past loading. Served from a local copy of jellyfin-web when there is one ([`find`]: the `web_dir` setting, then the distributions' install paths, then a copy the NOCTURNE server downloaded), else passed through from a Jellyfin source. Static files only (no token goes out, nothing is rewritten); every API call the page then makes comes back to the gateway itself.
use axum::extract::State as St;
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use crate::items::servers;
use crate::server::{Access, Routes};
use crate::state::{State, UpKind};

const TIMEOUT: Duration = Duration::from_secs(30);
/// The largest file of jellyfin-web is a few MB; anything far above that is not the web client.
const MAX: usize = 32 << 20;

/// Where distributions install jellyfin-web: Arch (`jellyfin-web`) and Jellyfin's own Debian/Ubuntu/Fedora packages use `/usr/share/jellyfin/web`; older and portable layouts the others.
pub const DISTRO_PATHS: &[&str] = &[
    "/usr/share/jellyfin-web",
    "/usr/share/jellyfin/web",
    "/usr/lib/jellyfin/bin/jellyfin-web",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// The `web_dir` setting or a distribution's package.
    Local,
    /// The copy the NOCTURNE server downloaded (`POST /api/v1/gateway/web/install`).
    Downloaded,
}

/// A local copy of jellyfin-web; `path` is canonical.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WebDir {
    pub source: Source,
    pub path: PathBuf,
    pub version: Option<String>,
}

/// `dir`, canonical, when it holds a web client (an `index.html`).
fn usable(dir: &Path) -> Option<PathBuf> {
    let c = std::fs::canonicalize(dir).ok()?;
    c.join("index.html").is_file().then_some(c)
}

/// The copy to serve: `setting` if it holds a web client, then the first of `distro` that does, then `downloaded` (the server's copy: `<dir>/web` with its version in `<dir>/version`).
pub fn find_in(
    setting: Option<&Path>,
    distro: &[&str],
    downloaded: Option<&Path>,
) -> Option<WebDir> {
    let local = setting
        .into_iter()
        .chain(distro.iter().map(Path::new))
        .find_map(usable)
        .map(|path| WebDir {
            source: Source::Local,
            path,
            version: None,
        });
    local.or_else(|| {
        let d = downloaded?;
        Some(WebDir {
            source: Source::Downloaded,
            path: usable(&d.join("web"))?,
            version: std::fs::read_to_string(d.join("version"))
                .ok()
                .map(|v| v.trim().to_string()),
        })
    })
}

/// [`find_in`] over [`DISTRO_PATHS`].
pub fn find(setting: Option<&Path>, downloaded: Option<&Path>) -> Option<WebDir> {
    find_in(setting, DISTRO_PATHS, downloaded)
}

/// What `/web` serves, for the server's status: `{source: local|downloaded|passthrough|none, path, version}`.
pub fn report(st: &State) -> serde_json::Value {
    if let Some(w) = &st.cfg().web {
        return serde_json::json!(w);
    }
    let pass = st
        .upstreams()
        .iter()
        .any(|u| matches!(u.kind, UpKind::Server { .. }));
    serde_json::json!({
        "source": if pass { "passthrough" } else { "none" },
        "path": null,
        "version": null,
    })
}

fn web_type(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "gif" => "image/gif",
        "wasm" => "application/wasm",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "eot" => "application/vnd.ms-fontobject",
        "txt" => "text/plain; charset=utf-8",
        _ => crate::stream::content_type(p),
    }
}

/// A file of the local copy `root` (canonical). `rel` is the URL path below `/web/` as sent (browsers send `node_modules.%40mui...` for an `@`); the canonical result of the decoded path must stay under `root`, so `..` (also encoded) and symlinks out are refused.
async fn local(root: &Path, rel: &str, req: &HeaderMap) -> Response {
    let rel = match crate::auth::pct_decode(rel, false) {
        r if r.is_empty() => "index.html".to_string(),
        r => r,
    };
    if rel.starts_with('/') || rel.contains('\\') || rel.contains('\0') {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(p) = tokio::fs::canonicalize(root.join(&rel)).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Ok(meta) = tokio::fs::metadata(&p).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !p.starts_with(root) || !meta.is_file() || meta.len() > MAX as u64 {
        return StatusCode::NOT_FOUND.into_response();
    }
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    let etag = format!("\"{:x}-{mtime:x}\"", meta.len());
    let ty = web_type(&p);
    // The start page and config.json name the hashed bundles: always revalidated. The rest changes only with an update of the copy.
    let cache = if ty.starts_with("text/html") || p.file_name().is_some_and(|n| n == "config.json")
    {
        "no-cache"
    } else {
        "public, max-age=86400"
    };
    let hdrs = [
        (header::CONTENT_TYPE, ty.to_string()),
        (header::CACHE_CONTROL, cache.to_string()),
        (header::ETAG, etag.clone()),
    ];
    if req
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == etag))
    {
        return (StatusCode::NOT_MODIFIED, hdrs).into_response();
    }
    match tokio::fs::read(&p).await {
        Ok(body) => (hdrs, body).into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn file(St(st): St<State>, req: HeaderMap, uri: Uri) -> Response {
    let path = uri.path();
    // `/web` and `/web/` are the client's start page, as on a real server.
    let start = path.eq_ignore_ascii_case("/web") || path.eq_ignore_ascii_case("/web/");
    if let Some(w) = st.cfg().web.clone() {
        let rel = if start {
            ""
        } else {
            path.get(5..).unwrap_or("")
        };
        return local(&w.path, rel, &req).await;
    }
    let pq = if start {
        "/web/index.html".to_string()
    } else if !path.rsplit('/').next().is_some_and(|f| f.contains('.')) {
        // Only file names: the request goes out with the server account's token, and a server also answers API routes under `/web` (`/web/ConfigurationPages`).
        return StatusCode::NOT_FOUND.into_response();
    } else {
        match uri.query() {
            Some(q) => format!("{path}?{q}"),
            None => path.to_string(),
        }
    };
    for s in servers(&st) {
        let Ok(Ok(resp)) = tokio::time::timeout(TIMEOUT, s.raw.get(&pq, &[])).await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let keep = |h: header::HeaderName| {
            resp.headers()
                .get(&h)
                .and_then(|v| v.to_str().ok())
                .map(|v| (h, v.to_string()))
        };
        let hdrs: Vec<_> = [header::CONTENT_TYPE, header::CACHE_CONTROL, header::ETAG]
            .into_iter()
            .filter_map(keep)
            .collect();
        let Ok(Ok(body)) = tokio::time::timeout(TIMEOUT, resp.bytes()).await else {
            continue;
        };
        if body.len() > MAX {
            continue;
        }
        let mut r = body.into_response();
        for (n, v) in hdrs {
            if let Ok(v) = v.parse() {
                r.headers_mut().insert(n, v);
            }
        }
        return r;
    }
    StatusCode::NOT_FOUND.into_response()
}

pub fn routes(r: Routes) -> Routes {
    // A real server sends `/` to its web client; browsers and the phone apps expect that.
    r.add("/", Access::Public, get(|| async { Redirect::to("/web/") }))
        .add_stream("/web", Access::Public, get(file))
        .add_stream("/web/", Access::Public, get(file))
        .add_stream("/web/{*path}", Access::Public, get(file))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web(dir: &Path) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("index.html"), "<html>").unwrap();
        dir.to_path_buf()
    }

    #[test]
    fn setting_then_distro_then_download() {
        let t = tempfile::tempdir().unwrap();
        let set = web(&t.path().join("set"));
        let d1 = t.path().join("d1"); // not installed
        let d2 = web(&t.path().join("d2"));
        let dl = t.path().join("dl");
        web(&dl.join("web"));
        std::fs::write(dl.join("version"), "12.4\n").unwrap();
        let distro = [d1.to_str().unwrap(), d2.to_str().unwrap()];
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap();

        let w = find_in(Some(&set), &distro, Some(&dl)).unwrap();
        assert_eq!((w.source, w.path), (Source::Local, canon(&set)));
        // A setting without a web client falls through.
        let w = find_in(Some(&d1), &distro, Some(&dl)).unwrap();
        assert_eq!((w.source, w.path), (Source::Local, canon(&d2)));
        let w = find_in(None, &distro[..1], Some(&dl)).unwrap();
        assert_eq!(w.source, Source::Downloaded);
        assert_eq!(w.path, canon(&dl.join("web")));
        assert_eq!(w.version.as_deref(), Some("12.4"));
        assert_eq!(find_in(None, &distro[..1], None), None);
        assert_eq!(find_in(None, &[], Some(&d1)), None);
    }
}
