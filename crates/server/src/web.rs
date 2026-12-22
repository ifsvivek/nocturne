//! The web dashboard: the files of `crates/server/web/` embedded at build time (`build.rs`) and served at `/`. Unknown paths outside `/api` get `index.html` (client-side routing); unknown `/api` paths are a JSON 404.
use crate::api::ApiErr;
use axum::extract::Request;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

include!(concat!(env!("OUT_DIR"), "/web_files.rs"));

/// Strict: the dashboard loads only its own files and talks only to this server.
pub const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";

/// Shown until the dashboard files exist.
const PLACEHOLDER: &str = "<!doctype html><meta charset=utf-8><title>NOCTURNE server</title><p>The NOCTURNE server is running. The dashboard is not part of this build; use the API at <code>/api/v1</code>.";

fn mime(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "webmanifest" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub fn file(path: &str) -> Option<(&'static str, &'static [u8])> {
    FILES
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(p, b)| (mime(p), *b))
}

pub async fn serve(req: Request) -> Response {
    let path = req.uri().path();
    if path.starts_with("/api/") || path == "/api" {
        return ApiErr::not_found().into_response();
    }
    let rel = path.trim_start_matches('/');
    let hit = file(rel).or_else(|| file("index.html"));
    match hit {
        Some((m, b)) => (
            [
                (header::CONTENT_TYPE, m),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
                (header::CACHE_CONTROL, "no-cache"),
                (header::CONTENT_SECURITY_POLICY, CSP),
                (header::X_FRAME_OPTIONS, "DENY"),
                (header::REFERRER_POLICY, "no-referrer"),
            ],
            b,
        )
            .into_response(),
        None => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8"),
                (header::CONTENT_SECURITY_POLICY, CSP),
            ],
            PLACEHOLDER,
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The dashboard ships the generated design files (`python3 brand/gen_tokens.py` and `gen_marks.py` write both sides) and names no colour of its own.
    #[test]
    fn the_design_files_are_embedded_and_current() {
        let text = |p: &str| std::str::from_utf8(file(p).expect(p).1).unwrap();
        assert_eq!(
            text("tokens.css"),
            include_str!("../../../brand/tokens.css")
        );
        assert_eq!(text("js/look.js"), include_str!("../../../brand/look.js"));
        assert_eq!(
            text("favicon.svg"),
            include_str!("../../../brand/svg/server-icon-small.svg")
        );
        for f in ["mark-disc.svg", "mark-beam.svg"] {
            assert_eq!(file(f).unwrap().0, "image/svg+xml");
        }
        let css = text("app.css");
        assert!(
            !css.contains('#') && !css.contains("rgb(") && !css.contains("rgba("),
            "raw colour in app.css"
        );
    }
}
