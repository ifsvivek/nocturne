//! Collections (BoxSets) for gateway clients (docs/dev/PARITY.md row 20): one list shared by every account, stored with the playlists' store (`collections.json`, see `playlists.rs`). A gateway-side overlay, not a server write (docs/WRITES.md).
//! Changing a collection needs the right to edit the library (`playlists::may_edit_collections`: an administrator account or an owner of the shared watched state); reading one needs nothing beyond what its items need, since every item is looked up as the reading account.
use crate::auth::status_json;
use crate::items::json_out;
use crate::lists::Query;
use crate::playlists::{
    Kind, canon, create, deny, edit, may_edit_collections, no_content, not_found, push, valid_ids,
};
use crate::server::{Access, Routes};
use crate::state::State;
use axum::extract::{Path, State as St};
use axum::http::{StatusCode, Uri};
use axum::response::Response;
use axum::routing::post;
use serde_json::json;
use std::collections::HashMap;

/// `POST /Collections?name=&ids=`
async fn create_collection(St(st): St<State>, uri: Uri) -> Response {
    if !may_edit_collections() {
        return deny("Not allowed to edit collections");
    }
    let q = Query::parse(uri.query());
    let name = crate::playlists::clean(q.get("name").unwrap_or(""));
    if name.is_empty() {
        return status_json(StatusCode::BAD_REQUEST, "A collection needs a name");
    }
    let ids = valid_ids(&st, &q.csv("ids"));
    let id = create(&st, Kind::Collection, &name, "", &ids);
    json_out(&st, &json!({"Id": id}))
}

fn collection_id(p: &HashMap<String, String>) -> &str {
    p.get("collectionId").map_or("", String::as_str)
}

/// `POST /Collections/{id}/Items?ids=`
async fn add_items(
    St(st): St<State>,
    Path(p): Path<HashMap<String, String>>,
    uri: Uri,
) -> Response {
    if !may_edit_collections() {
        return deny("Not allowed to edit collections");
    }
    let ids = valid_ids(&st, &Query::parse(uri.query()).csv("ids"));
    // An item is in a collection once.
    let done = edit(&st, Kind::Collection, collection_id(&p), |l, seq| {
        let ids = ids
            .into_iter()
            .filter(|i| !l.items.iter().any(|e| &e.item == i))
            .collect();
        push(l, seq, ids)
    });
    if done.is_some() {
        no_content()
    } else {
        not_found()
    }
}

/// `DELETE /Collections/{id}/Items?ids=`: the items to take out (not entry ids).
async fn remove_items(
    St(st): St<State>,
    Path(p): Path<HashMap<String, String>>,
    uri: Uri,
) -> Response {
    if !may_edit_collections() {
        return deny("Not allowed to edit collections");
    }
    let gone = canon(&Query::parse(uri.query()).csv("ids"));
    let done = edit(&st, Kind::Collection, collection_id(&p), |l, _| {
        l.items.retain(|e| !gone.contains(&e.item))
    });
    if done.is_some() {
        no_content()
    } else {
        not_found()
    }
}

pub fn routes(r: Routes) -> Routes {
    r.add("/Collections", Access::Auth, post(create_collection))
        .add(
            "/Collections/{collectionId}/Items",
            Access::Auth,
            post(add_items).delete(remove_items),
        )
}
