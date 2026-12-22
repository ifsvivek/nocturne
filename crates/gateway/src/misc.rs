//! Small routes answered by the gateway alone that clients call at start-up: display preferences and user configuration (the gateway's own overlay, never a server's), client log upload, bitrate test, and the empty answers the web client needs for features the gateway does not have.
use crate::server::{Access, Routes};
use crate::state::State;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Query, State as St};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Language, country and rating lists for the settings pages: the same on every server, so the first one that answers is passed through (no ids, no paths) and kept for the life of the process.
#[derive(Default)]
pub struct Localization(Mutex<BTreeMap<&'static str, Value>>);

async fn localization(st: State, what: &'static str) -> Response {
    if let Some(v) = st.ext::<Localization>().0.lock().unwrap().get(what) {
        return Json(v.clone()).into_response();
    }
    for s in crate::items::servers(&st) {
        let pq = format!("/Localization/{what}");
        if let Some(v) = crate::items::get_json(&st, &s, &pq, true).await
            && v.is_array()
        {
            st.ext::<Localization>()
                .0
                .lock()
                .unwrap()
                .insert(what, (*v).clone());
            return crate::items::json_out(&st, &v);
        }
    }
    Json(json!([])).into_response()
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct SizeQuery {
    size: Option<usize>,
}

const MAX_TEST_BYTES: usize = 5 << 20;

/// `GET /Playback/BitrateTest?Size=N`: N bytes (capped at 5 MiB) that do not compress, so clients measure the link.
async fn bitrate_test(Query(q): Query<SizeQuery>) -> Response {
    let n = q.size.unwrap_or(500_000).min(MAX_TEST_BYTES);
    let chunk = crate::auth::random_bytes::<4096>();
    let body: Vec<u8> = chunk.iter().copied().cycle().take(n).collect();
    (
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        body,
    )
        .into_response()
}

/// Accepted and dropped: client crash logs are not kept.
async fn client_log(_: Bytes) -> Json<Value> {
    Json(json!({"FileName": "client.log"}))
}

pub fn routes(r: Routes) -> Routes {
    r.add("/Playback/BitrateTest", Access::Auth, get(bitrate_test))
        .add("/ClientLog/Document", Access::Auth, post(client_log))
        .add(
            "/Localization/Cultures",
            Access::Auth,
            get(|St(st): St<State>| localization(st, "Cultures")),
        )
        .add(
            "/Localization/Countries",
            Access::Auth,
            get(|St(st): St<State>| localization(st, "Countries")),
        )
        .add(
            "/Localization/ParentalRatings",
            Access::Auth,
            get(|St(st): St<State>| localization(st, "ParentalRatings")),
        )
        // The web client's network check: never "local", so it measures the link and picks a bitrate.
        .add(
            "/System/Endpoint",
            Access::Auth,
            get(|| async { Json(json!({"IsLocal": false, "IsInNetwork": false})) }),
        )
        // SyncPlay stays in NOCTURNE (plan section 1): no groups.
        .add(
            "/SyncPlay/List",
            Access::Auth,
            get(|| async { Json(json!([])) }),
        )
        // No Live TV: jellyfin-web's Home still asks for programs and throws on a 404.
        .add(
            "/LiveTv/Programs",
            Access::Auth,
            get(|| async { Json(json!({"Items": [], "TotalRecordCount": 0, "StartIndex": 0})) }),
        )
        // Library grouping on the home settings page: the merged views are never grouped.
        .add(
            "/UserViews/GroupingOptions",
            Access::Auth,
            get(|| async { Json(json!([])) }),
        )
        .add(
            "/Users/{userId}/GroupingOptions",
            Access::Auth,
            get(|| async { Json(json!([])) }),
        )
}
