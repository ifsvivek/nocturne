//! `GET /Genres/{name}`, `/MusicGenres/{name}`, `/Studios/{name}`, `/Persons/{name}`, `/Artists/{name}` (docs/dev/PARITY.md row 22): one name as the list routes show it, merged across servers with the same gateway id.
//! Names come from the servers only, as in the lists (the local library has no name pages); unknown everywhere is a 404.
//! Behaviour and API shapes follow the Jellyfin OpenAPI document; no code is taken from Jellyfin.
use crate::items::{self, client_token, fan_out, json_out};
use crate::lists::{Group, Query, enc, encode_query};
use crate::server::{Access, Routes};
use crate::state::State;
use axum::extract::{Path, State as St};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

async fn name_detail(
    st: State,
    kind: &'static str,
    name: String,
    h: HeaderMap,
    u: Uri,
) -> Response {
    let (q, tok) = (Query::parse(u.query()), client_token(&h, &u));
    let rw = items::rw(&st);
    let mut futs = vec![];
    for s in items::servers(&st) {
        let Some(mut pairs) = items::translate(&st.ids, &q, &s.key) else {
            continue;
        };
        pairs.push(("userId".into(), s.user_id.clone()));
        let pq = format!("/{kind}/{}?{}", enc(&name), encode_query(&pairs));
        let st2 = st.clone();
        futs.push(async move { (s.clone(), items::get_json(&st2, &s, &pq, true).await) });
    }
    let mut copies = vec![];
    for (s, v) in fan_out(futs).await {
        if let Some(e) = v.and_then(|v| items::server_entry(&st, &rw, &s, (*v).clone())) {
            copies.push(e);
        }
    }
    let Some(first) = copies.first() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // The key the list routes use, so the id is the same in both.
    let key = format!(
        "name:/{kind}:{}",
        first.dto["Name"].as_str().unwrap_or(&name).to_lowercase()
    );
    let g = Group {
        key: Some(key),
        copies,
    };
    match items::finish(&st, vec![g], tok.as_deref())
        .into_iter()
        .next()
    {
        Some(v) => json_out(&st, &v),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub fn routes(r: Routes) -> Routes {
    macro_rules! name_route {
        ($r:expr, $kind:literal) => {
            $r.add(
                concat!("/", $kind, "/{name}"),
                Access::Auth,
                get(
                    |St(st): St<State>, Path(name): Path<String>, h: HeaderMap, u: Uri| async move {
                        name_detail(st, $kind, name, h, u).await
                    },
                ),
            )
        };
    }
    let r = name_route!(r, "Genres");
    let r = name_route!(r, "MusicGenres");
    let r = name_route!(r, "Studios");
    let r = name_route!(r, "Persons");
    name_route!(r, "Artists")
}
