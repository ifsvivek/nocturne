//! Small routes native clients call at start-up or on a detail page (docs/dev/PARITY.md row 30): time, media folders, the root folder, image infos, fonts, theme media, extra parts, instant mix, upcoming episodes, trailers and years.
//! Item-bound lists are the server's own answer for an item of a server and an empty list for a local item. Nothing here transcodes or writes.
//! Behaviour and API shapes follow the Jellyfin OpenAPI document; no code is taken from Jellyfin.
use crate::idmap::{Gid, Member, key_merge};
use crate::items::{self, client_token, json_out};
use crate::lists::{Query, enc, encode_query};
use crate::local_dto;
use crate::server::{Access, Routes};
use crate::state::State;
use axum::Json;
use axum::extract::{Path, State as St};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::{Value, json};
use std::collections::HashSet;

fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

fn empty_result() -> Value {
    json!({"Items": [], "TotalRecordCount": 0, "StartIndex": 0})
}

/// `GET /GetUtcTime`: clients use it to measure the clock offset.
/// In milliseconds: SyncPlay clients align their players by it.
async fn utc_time() -> Json<Value> {
    use nocturne_jellyfin_user::syncplay::{format_utc, now_ms};
    let now = format_utc(now_ms());
    Json(json!({"RequestReceptionTime": now, "ResponseTransmissionTime": now}))
}

/// `GET /Library/MediaFolders`: the merged libraries.
async fn media_folders(St(st): St<State>) -> Response {
    let v = items::views(&st).await;
    let n = v.len();
    json_out(
        &st,
        &json!({"Items": v, "TotalRecordCount": n, "StartIndex": 0}),
    )
}

/// `GET /Items/Root` (and the older per-user form): the folder above the libraries.
async fn root_folder(St(st): St<State>) -> Response {
    let id = Gid::of(&key_merge("root")).to_string();
    json_out(
        &st,
        &json!({"Name": "Media Folders", "ServerId": items::rw(&st).server_id, "Id": id, "Type": "UserRootFolder",
                "IsFolder": true, "LocationType": "FileSystem", "ImageTags": {}, "BackdropImageTags": [],
                "UserData": {"PlaybackPositionTicks": 0, "PlayCount": 0, "IsFavorite": false, "Played": false, "Key": id}}),
    )
}

/// `GET /Items/{id}/Images`: the pictures the item reports, by type and index. Sizes are not measured.
async fn image_infos(St(st): St<State>, Path(id): Path<String>, h: HeaderMap, u: Uri) -> Response {
    let tok = client_token(&h, &u);
    let Some((gid, _)) = st.ids.resolve_str(&id) else {
        return not_found();
    };
    let Some(d) = items::detail(&st, gid, tok.as_deref()).await else {
        return not_found();
    };
    let mut out = vec![];
    for (t, tag) in d["ImageTags"].as_object().into_iter().flatten() {
        if let Some(tag) = tag.as_str() {
            out.push(json!({"ImageType": t, "ImageTag": tag, "Size": 0}));
        }
    }
    for (i, tag) in d["BackdropImageTags"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        out.push(json!({"ImageType": "Backdrop", "ImageIndex": i, "ImageTag": tag, "Size": 0}));
    }
    json_out(&st, &Value::Array(out))
}

/// `GET /FallbackFont/Fonts`: the gateway ships no fonts (the client's own renderer falls back).
async fn fonts() -> Json<Value> {
    Json(json!([]))
}

/// The typed children of a local item (`f` builds them in the library), as finished DTOs. `None` when the item has no local copy.
async fn local_list<F>(
    st: &State,
    members: &[Member],
    tok: Option<&str>,
    f: F,
) -> Option<Vec<Value>>
where
    F: FnOnce(&nocturne_local::Library, &str, &local_dto::Ctx<'_>) -> Vec<Value> + Send + 'static,
{
    let m = members.iter().find(|m| m.source == local_dto::SRC)?;
    let src = local_dto::src_of(&local_dto::parse_member(&m.id)?);
    let l = items::locals(st).into_iter().find(|l| l.id == src)?;
    let (st2, id, server_id) = (st.clone(), m.id.clone(), items::rw(st).server_id);
    let list = tokio::task::spawn_blocking(move || {
        let h = items::hub(&st2);
        local_dto::with_lib(&st2, src, |lib| {
            let cx = local_dto::Ctx {
                ids: &st2.ids,
                alias: &h.alias,
                server_id: &server_id,
                src,
            };
            f(&*lib, &id, &cx)
        })
    })
    .await
    .ok()
    .flatten()?;
    let entries = list
        .into_iter()
        .filter_map(|d| items::local_entry(&l, d))
        .collect();
    Some(items::finish(st, items::singles(entries), tok))
}

/// What an item-bound list route answers for a local item: its extras, trailers, theme media and further parts. `None` for a route that has nothing local.
pub async fn local_answer(
    st: &State,
    gid: Gid,
    members: &[Member],
    tail: &str,
    tok: Option<&str>,
) -> Option<Value> {
    let owner = gid.to_string();
    let result = |v: Vec<Value>| {
        let n = v.len();
        json!({"Items": v, "TotalRecordCount": n, "StartIndex": 0, "OwnerId": owner})
    };
    if tail == "AdditionalParts" {
        let parts = local_list(st, members, tok, local_dto::parts_of).await?;
        let n = parts.len();
        return Some(json!({"Items": parts, "TotalRecordCount": n, "StartIndex": 0}));
    }
    if !matches!(
        tail,
        "SpecialFeatures" | "LocalTrailers" | "ThemeSongs" | "ThemeVideos" | "ThemeMedia"
    ) {
        return None;
    }
    let all = local_list(st, members, tok, local_dto::extras_of)
        .await
        .unwrap_or_default();
    let of = |keep: &dyn Fn(&str) -> bool| -> Vec<Value> {
        all.iter()
            .filter(|d| keep(d["ExtraType"].as_str().unwrap_or("")))
            .cloned()
            .collect()
    };
    Some(match tail {
        "SpecialFeatures" => Value::Array(of(&|t| {
            !matches!(t, "Trailer" | "ThemeSong" | "ThemeVideo")
        })),
        "LocalTrailers" => Value::Array(of(&|t| t == "Trailer")),
        "ThemeSongs" => result(of(&|t| t == "ThemeSong")),
        "ThemeVideos" => result(of(&|t| t == "ThemeVideo")),
        _ => json!({
            "ThemeVideosResult": result(of(&|t| t == "ThemeVideo")),
            "ThemeSongsResult": result(of(&|t| t == "ThemeSong")),
            "SoundtrackSongsResult": result(vec![]),
        }),
    })
}

/// `GET /Items/{id}/Specials`: the extras that are neither trailers nor theme media (the same list as `SpecialFeatures`).
async fn specials(St(st): St<State>, Path(id): Path<String>, h: HeaderMap, u: Uri) -> Response {
    let tok = client_token(&h, &u);
    let Some((gid, members)) = st.ids.resolve_str(&id) else {
        return not_found();
    };
    let v = local_answer(&st, gid, &members, "SpecialFeatures", tok.as_deref())
        .await
        .unwrap_or_else(|| json!([]));
    json_out(&st, &v)
}

/// One item's list from the server that has it (`/{prefix}/{id}/{tail}`), items converted like any other list; an item the servers do not have (a local one) gets the empty list.
async fn item_list(
    st: State,
    id: String,
    h: HeaderMap,
    u: Uri,
    prefix: &'static str,
    tail: &'static str,
    owner: bool,
) -> Response {
    let (q, tok) = (Query::parse(u.query()), client_token(&h, &u));
    let Some((gid, members)) = st.ids.resolve_str(&id) else {
        return not_found();
    };
    let mut empty = empty_result();
    if owner {
        empty["OwnerId"] = json!(gid.to_string());
    }
    let Some((s, up)) = items::servers(&st).into_iter().find_map(|s| {
        members
            .iter()
            .find(|m| m.source == s.key)
            .map(|m| (s.clone(), m.id.clone()))
    }) else {
        if let Some(v) = local_answer(&st, gid, &members, tail, tok.as_deref()).await {
            return json_out(&st, &v);
        }
        return json_out(&st, &empty);
    };
    let Some(mut pairs) = items::translate(&st.ids, &q, &s.key) else {
        return json_out(&st, &empty);
    };
    pairs.push(("userId".into(), s.user_id.clone()));
    let pq = format!("/{prefix}/{}/{tail}?{}", enc(&up), encode_query(&pairs));
    let Some(v) = items::get_json(&st, &s, &pq, true).await else {
        return json_out(&st, &empty);
    };
    let rw = items::rw(&st);
    let (list, n) = items::items_of(&v);
    let converted: Vec<Value> = list
        .into_iter()
        .filter_map(|d| items::server_entry(&st, &rw, &s, d))
        .flat_map(|e| items::finish(&st, items::singles(vec![e]), tok.as_deref()))
        .collect();
    let mut out = empty;
    out["Items"] = Value::Array(converted);
    out["TotalRecordCount"] = n.into();
    json_out(&st, &out)
}

/// A server-wide list (`/Shows/Upcoming`, `/Trailers`): every server's answer, converted and concatenated (soonest premiere first when items carry one), `dedupe` keeps one entry per name. Local items are not part of these lists.
async fn server_list(
    st: State,
    path: &'static str,
    h: HeaderMap,
    u: Uri,
    dedupe: bool,
) -> Response {
    let (q, tok) = (Query::parse(u.query()), client_token(&h, &u));
    let rw = items::rw(&st);
    let mut futs = vec![];
    for s in items::servers(&st) {
        let Some(mut pairs) = items::translate(&st.ids, &q, &s.key) else {
            continue;
        };
        pairs.push(("userId".into(), s.user_id.clone()));
        let pq = format!("{path}?{}", encode_query(&pairs));
        let st2 = st.clone();
        futs.push(async move { (s.clone(), items::get_json(&st2, &s, &pq, true).await) });
    }
    let mut out: Vec<Value> = vec![];
    let mut seen = HashSet::new();
    for (s, v) in items::fan_out(futs).await {
        for d in v.map(|v| items::items_of(&v).0).unwrap_or_default() {
            if dedupe && !seen.insert(d["Name"].as_str().unwrap_or("").to_lowercase()) {
                continue;
            }
            if let Some(e) = items::server_entry(&st, &rw, &s, d) {
                out.extend(items::finish(&st, items::singles(vec![e]), tok.as_deref()));
            }
        }
    }
    out.sort_by(|a, b| a["PremiereDate"].as_str().cmp(&b["PremiereDate"].as_str()));
    if let Some(n) = q.usize("Limit") {
        out.truncate(n);
    }
    let n = out.len();
    json_out(
        &st,
        &json!({"Items": out, "TotalRecordCount": n, "StartIndex": 0}),
    )
}

pub fn routes(r: Routes) -> Routes {
    macro_rules! list {
        ($prefix:literal, $tail:literal, $owner:literal) => {
            get(
                |St(st): St<State>, Path(id): Path<String>, h: HeaderMap, u: Uri| async move {
                    item_list(st, id, h, u, $prefix, $tail, $owner).await
                },
            )
        };
    }
    macro_rules! all {
        ($path:literal, $dedupe:literal) => {
            get(|St(st): St<State>, h: HeaderMap, u: Uri| async move {
                server_list(st, $path, h, u, $dedupe).await
            })
        };
    }
    r.add("/GetUtcTime", Access::Auth, get(utc_time))
        .add("/Library/MediaFolders", Access::Auth, get(media_folders))
        .add("/Items/Root", Access::Auth, get(root_folder))
        .add("/Users/{userId}/Items/Root", Access::Auth, get(root_folder))
        .add("/Items/{itemId}/Images", Access::Auth, get(image_infos))
        .add("/Items/{itemId}/Specials", Access::Auth, get(specials))
        .add("/FallbackFont/Fonts", Access::Auth, get(fonts))
        // No user pictures: clients draw the initial instead.
        .add("/UserImage", Access::Auth, get(|| async { not_found() }))
        .add(
            "/Users/{userId}/Images/{imageType}",
            Access::Auth,
            get(|| async { not_found() }),
        )
        .add(
            "/Items/{itemId}/ThemeSongs",
            Access::Auth,
            list!("Items", "ThemeSongs", true),
        )
        .add(
            "/Items/{itemId}/ThemeVideos",
            Access::Auth,
            list!("Items", "ThemeVideos", true),
        )
        .add(
            "/Videos/{itemId}/AdditionalParts",
            Access::Auth,
            list!("Videos", "AdditionalParts", false),
        )
        .add(
            "/Items/{itemId}/InstantMix",
            Access::Auth,
            list!("Items", "InstantMix", false),
        )
        .add(
            "/Shows/Upcoming",
            Access::Auth,
            all!("/Shows/Upcoming", false),
        )
        .add("/Trailers", Access::Auth, all!("/Trailers", false))
}
