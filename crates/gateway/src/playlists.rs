//! Playlists for gateway clients (docs/dev/PARITY.md row 21) and the store shared with `collections.rs`.
//! A gateway-side overlay, not a server write (docs/WRITES.md): per account a list of gateway item ids in `playlists.json` (collections: one shared list in `collections.json`), written atomically with mode 0600. Items of any source are referenced by gateway id; one that no source knows any more silently drops out of the answers and stays in the file, so a source that is only offline for a while loses nothing.
//! Behaviour and API shapes follow the Jellyfin OpenAPI document; no code is taken from Jellyfin.
use crate::auth::{iso, status_json, unix_now};
use crate::idmap::Gid;
use crate::items::{self, client_token, fan_out, json_out};
use crate::lists::{MAX_PAGE, Query};
use crate::server::{Access, Routes};
use crate::state::State;
use axum::body::Bytes;
use axum::extract::{Path, State as St};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

/// Entries per list (a request past it adds up to the limit and ignores the rest).
const MAX_ITEMS: usize = 10_000;
/// Items resolved for a list's own DTO (image, runtime): a long list shows the sum of its first ones only.
const DTO_ITEMS: usize = 30;
const NAME_MAX: usize = 200;

/// Which of the two stores.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Playlist,
    Collection,
}

/// One entry: `entry` is the `PlaylistItemId` clients keep, `item` the gateway id of what it points to.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Ent {
    pub entry: String,
    pub item: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct List {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub media_type: String,
    pub created: u64,
    pub items: Vec<Ent>,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct File {
    version: u32,
    seq: u64,
    /// Account id to its lists; collections use the owner "".
    owners: HashMap<String, Vec<List>>,
}

/// Both files, loaded on first use. One shared instance per process (`state.ext::<Stores>()`).
#[derive(Default)]
pub struct Stores {
    pl: Mutex<Option<File>>,
    co: Mutex<Option<File>>,
}

/// Load the store, run `f` on it and, when it says so, write it back.
pub(crate) fn run<R>(st: &State, kind: Kind, f: impl FnOnce(&mut File) -> (R, bool)) -> R {
    let s = st.ext::<Stores>();
    let (cell, name) = match kind {
        Kind::Playlist => (&s.pl, "playlists.json"),
        Kind::Collection => (&s.co, "collections.json"),
    };
    let path = st.paths.data.join(name);
    let mut g = cell.lock().unwrap();
    let file = g.get_or_insert_with(|| {
        std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    });
    let (r, dirty) = f(file);
    if dirty {
        file.version = 1;
        let bytes = serde_json::to_vec(&*file).unwrap_or_default();
        if let Err(e) = crate::config::write_private(&path, &bytes) {
            crate::glog!("cannot write {name}: {e}");
        }
    }
    r
}

/// Whose lists the current request sees: its account's (outside a request the `users.toml` account's); collections are everyone's.
fn owner(st: &State, kind: Kind) -> String {
    match kind {
        Kind::Collection => String::new(),
        Kind::Playlist => crate::policy::current()
            .map(|a| a.id)
            .unwrap_or_else(|| st.users.user_id()),
    }
}

/// A new 128-bit id (list or entry): a hash of the clock and a counter that only grows, so it is unique and needs no random source.
pub(crate) fn fresh(seq: &mut u64, tag: &str) -> String {
    *seq += 1;
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    Gid::of(&format!("{tag}:{t}:{seq}")).to_string()
}

/// Run `f` on one list of the current account (the shared one for collections); `None` when there is no such list.
pub(crate) fn edit<R>(
    st: &State,
    kind: Kind,
    raw: &str,
    f: impl FnOnce(&mut List, &mut u64) -> R,
) -> Option<R> {
    let id = Gid::parse(raw)?.to_string();
    let who = owner(st, kind);
    run(st, kind, |file| {
        let File { seq, owners, .. } = file;
        match owners
            .get_mut(&who)
            .and_then(|v| v.iter_mut().find(|l| l.id == id))
        {
            Some(l) => (Some(f(l, seq)), true),
            None => (None, false),
        }
    })
}

pub(crate) fn lists_of(st: &State, kind: Kind) -> Vec<List> {
    let who = owner(st, kind);
    run(st, kind, |f| {
        (f.owners.get(&who).cloned().unwrap_or_default(), false)
    })
}

/// One list by id: the account's playlist, else a collection.
fn lookup(st: &State, id: &str) -> Option<(Kind, List)> {
    let id = Gid::parse(id)?.to_string();
    [Kind::Playlist, Kind::Collection]
        .into_iter()
        .find_map(|k| Some((k, lists_of(st, k).into_iter().find(|l| l.id == id)?)))
}

/// The gateway id of the first entry of the list `id` (any account's, for the public image route: list ids are unguessable); its picture is the list's cover.
pub(crate) fn first_item(st: &State, id: &str) -> Option<String> {
    let id = Gid::parse(id)?.to_string();
    [Kind::Playlist, Kind::Collection]
        .into_iter()
        .find_map(|k| {
            run(st, k, |f| {
                let r = f
                    .owners
                    .values()
                    .flatten()
                    .find(|l| l.id == id)
                    .and_then(|l| l.items.first().map(|e| e.item.clone()));
                (r, false)
            })
        })
}

/// Add a list; returns its id.
pub(crate) fn create(st: &State, kind: Kind, name: &str, media: &str, ids: &[String]) -> String {
    let who = owner(st, kind);
    run(st, kind, |f| {
        let id = fresh(&mut f.seq, "list");
        let items = ids
            .iter()
            .take(MAX_ITEMS)
            .map(|i| Ent {
                entry: fresh(&mut f.seq, "entry"),
                item: i.clone(),
            })
            .collect();
        f.owners.entry(who).or_default().push(List {
            id: id.clone(),
            name: name.into(),
            media_type: media.into(),
            created: unix_now(),
            items,
        });
        (id, true)
    })
}

/// Append `ids` to a list (up to the limit).
pub(crate) fn push(l: &mut List, seq: &mut u64, ids: Vec<String>) {
    for i in ids {
        if l.items.len() >= MAX_ITEMS {
            break;
        }
        l.items.push(Ent {
            entry: fresh(seq, "entry"),
            item: i,
        });
    }
}

pub(crate) fn clean(s: &str) -> String {
    s.trim().chars().take(NAME_MAX).collect()
}

/// The ids a gateway handed out, in the canonical spelling; others are skipped (a list never points to something nobody can resolve).
pub(crate) fn valid_ids(st: &State, raw: &[String]) -> Vec<String> {
    raw.iter()
        .filter_map(|s| Some(st.ids.resolve_str(s)?.0.to_string()))
        .collect()
}

pub(crate) fn canon(raw: &[String]) -> HashSet<String> {
    raw.iter()
        .filter_map(|s| Some(Gid::parse(s)?.to_string()))
        .collect()
}

pub(crate) fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

pub(crate) fn not_found() -> Response {
    StatusCode::NOT_FOUND.into_response()
}

pub(crate) fn deny(msg: &str) -> Response {
    status_json(StatusCode::FORBIDDEN, msg)
}

/// Collections change what every account sees, so they need the right to edit the library: an administrator towards apps, or an owner of the shared watched state; the standalone account is both. Playlists need an account that keeps history (a guest does not).
pub(crate) fn may_edit_collections() -> bool {
    crate::policy::current().is_none_or(|a| a.admin || a.shared)
}

pub(crate) fn may_keep_playlists() -> bool {
    crate::policy::history()
}

// ---------------------------------------------------------------- DTOs

/// The entries `skip..skip+take` as the clients' item DTOs (`PlaylistItemId` on playlist entries); gone items are left out.
pub(crate) async fn resolve(
    st: &State,
    kind: Kind,
    l: &List,
    tok: Option<&str>,
    skip: usize,
    take: usize,
) -> Vec<Value> {
    let futs: Vec<_> = l
        .items
        .iter()
        .skip(skip)
        .take(take)
        .map(|e| {
            let (st, tok, e) = (st.clone(), tok.map(String::from), e.clone());
            async move {
                let mut d = items::detail(&st, Gid::parse(&e.item)?, tok.as_deref()).await?;
                if kind == Kind::Playlist {
                    d["PlaylistItemId"] = e.entry.into();
                }
                Some(d)
            }
        })
        .collect();
    fan_out(futs).await.into_iter().flatten().collect()
}

/// The list as an item: Playlist or BoxSet, image of its first item, runtime of the first `DTO_ITEMS`.
pub(crate) async fn dto(st: &State, kind: Kind, l: &List, tok: Option<&str>) -> Value {
    let kids = resolve(st, kind, l, tok, 0, DTO_ITEMS).await;
    let runtime: i64 = kids
        .iter()
        .map(|k| k["RunTimeTicks"].as_i64().unwrap_or(0))
        .sum();
    let mut tags = json!({});
    if let Some(t) = kids
        .first()
        .and_then(|k| k["ImageTags"]["Primary"].as_str())
    {
        tags["Primary"] = t.into();
    }
    let ids: Vec<&str> = l.items.iter().map(|e| e.entry.as_str()).collect();
    let mut d = json!({
        "Name": l.name, "SortName": l.name.to_lowercase(), "ServerId": st.users.server_id(), "Id": l.id,
        "Etag": Gid::of(&format!("{}|{}|{}", l.id, l.name, ids.join(","))).to_string(),
        "DateCreated": iso(l.created), "CanDelete": true, "CanDownload": false, "IsFolder": true,
        "ChildCount": l.items.len(), "RunTimeTicks": runtime, "LocationType": "Virtual",
        "ImageTags": tags, "BackdropImageTags": [],
        "UserData": {"PlaybackPositionTicks": 0, "PlayCount": 0, "IsFavorite": false, "Played": false, "Key": l.id},
    });
    if kind == Kind::Playlist {
        let media = match l.media_type.as_str() {
            "" => kids
                .first()
                .and_then(|k| k["MediaType"].as_str())
                .unwrap_or("Video"),
            m => m,
        };
        d["Type"] = "Playlist".into();
        d["MediaType"] = media.into();
    } else {
        d["Type"] = "BoxSet".into();
    }
    d
}

fn page_of(items: Vec<Value>, total: usize, start: usize) -> Value {
    json!({"Items": items, "TotalRecordCount": total, "StartIndex": start})
}

// ---------------------------------------------------------------- hooks in the item routes

/// Is `id` a playlist or collection of the gateway?
pub fn exists(st: &State, id: &str) -> bool {
    lookup(st, id).is_some()
}

/// `GET /Items/{id}` of a playlist or collection.
pub async fn item(st: &State, gid: Gid, tok: Option<&str>) -> Option<Value> {
    let (kind, l) = lookup(st, &gid.to_string())?;
    Some(dto(st, kind, &l, tok).await)
}

/// `GET /Items` with a list as `ParentId` (its entries) or with `Ids` naming only lists; `None` for every other query.
pub async fn children(st: &State, q: &Query, tok: Option<&str>) -> Option<Value> {
    let (start, limit) = (
        q.usize("StartIndex").unwrap_or(0),
        q.usize("Limit").unwrap_or(MAX_PAGE).min(MAX_PAGE),
    );
    if let Some((kind, l)) = q.get("ParentId").and_then(|p| lookup(st, p)) {
        let v = resolve(st, kind, &l, tok, start, limit).await;
        return Some(page_of(v, l.items.len(), start));
    }
    let ids = q.csv("Ids");
    let found: Vec<(Kind, List)> = ids.iter().filter_map(|i| lookup(st, i)).collect();
    if ids.is_empty() || found.len() != ids.len() {
        return None;
    }
    let mut out = vec![];
    for (k, l) in &found {
        out.push(dto(st, *k, l, tok).await);
    }
    Some(page_of(out, found.len(), 0))
}

/// `GET /Items?IncludeItemTypes=Playlist|BoxSet`: the account's playlists and the collections first, then what the sources have. First page only.
/// ponytail: later pages and the total of a paged walk ignore ours; page them with the sources' answer when someone keeps hundreds of lists.
pub async fn merge_into(st: &State, q: &Query, tok: Option<&str>, v: &mut Value) {
    let types = q.csv("IncludeItemTypes");
    let is = |t: &str, n: &str| t.eq_ignore_ascii_case(n);
    if types.is_empty()
        || types.iter().any(|t| !is(t, "Playlist") && !is(t, "BoxSet"))
        || q.usize("StartIndex").unwrap_or(0) != 0
    {
        return;
    }
    let term = q.get("SearchTerm").map(str::to_lowercase);
    let mut mine = vec![];
    for kind in [Kind::Playlist, Kind::Collection] {
        let name = if kind == Kind::Playlist {
            "Playlist"
        } else {
            "BoxSet"
        };
        if !types.iter().any(|t| is(t, name)) {
            continue;
        }
        let mut ls = lists_of(st, kind);
        ls.retain(|l| {
            term.as_ref()
                .is_none_or(|t| l.name.to_lowercase().contains(t))
        });
        ls.sort_by_key(|l| l.name.to_lowercase());
        for l in &ls {
            mine.push(dto(st, kind, l, tok).await);
        }
    }
    if mine.is_empty() {
        return;
    }
    let n = mine.len() as u64;
    mine.extend(v["Items"].as_array().cloned().unwrap_or_default());
    if let Some(l) = q.usize("Limit") {
        mine.truncate(l);
    }
    v["TotalRecordCount"] = (v["TotalRecordCount"].as_u64().unwrap_or(0) + n).into();
    v["Items"] = mine.into();
}

/// `DELETE /Items/{id}`: delete one of the account's playlists or a collection. Media and anything else is never deleted through the gateway.
pub async fn delete_item(St(st): St<State>, Path(p): Path<HashMap<String, String>>) -> Response {
    let raw = p.get("itemId").map_or("", String::as_str);
    let Some((kind, l)) = lookup(&st, raw) else {
        // 404, not 403: the gateway has nothing of that id to delete (media is never deleted through it).
        return not_found();
    };
    if kind == Kind::Collection && !may_edit_collections() {
        return deny("Not allowed to edit collections");
    }
    let who = owner(&st, kind);
    run(&st, kind, |f| {
        if let Some(v) = f.owners.get_mut(&who) {
            v.retain(|x| x.id != l.id);
        }
        ((), true)
    });
    no_content()
}

// ---------------------------------------------------------------- routes

/// The body fields of a create or update call (any key case), with the query as a fallback.
struct Req {
    name: Option<String>,
    ids: Option<Vec<String>>,
    media: Option<String>,
}

fn req(q: &Query, body: &[u8]) -> Req {
    let b = crate::jsonbody::parse_value(body).unwrap_or(Value::Null);
    let ids = match b["ids"].as_array() {
        Some(a) => Some(
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect(),
        ),
        None => q.get("ids").map(|_| q.csv("ids")),
    };
    Req {
        name: b["name"]
            .as_str()
            .or_else(|| q.get("name"))
            .map(clean)
            .filter(|n| !n.is_empty()),
        ids,
        media: b["mediatype"]
            .as_str()
            .or_else(|| q.get("mediaType"))
            .map(String::from),
    }
}

fn q_of(uri: &Uri) -> Query {
    Query::parse(uri.query())
}

fn arg<'a>(p: &'a HashMap<String, String>, k: &str) -> &'a str {
    p.get(k).map_or("", String::as_str)
}

/// `POST /Playlists`
async fn create_playlist(St(st): St<State>, uri: Uri, body: Bytes) -> Response {
    if !may_keep_playlists() {
        return deny("This account keeps no playlists");
    }
    let r = req(&q_of(&uri), &body);
    let Some(name) = r.name else {
        return status_json(StatusCode::BAD_REQUEST, "A playlist needs a name");
    };
    let ids = valid_ids(&st, &r.ids.unwrap_or_default());
    let id = create(
        &st,
        Kind::Playlist,
        &name,
        r.media.as_deref().unwrap_or(""),
        &ids,
    );
    json_out(&st, &json!({"Id": id}))
}

/// `GET /Playlists/{id}`: `PlaylistDto` (no sharing: every playlist is the owner's alone).
async fn get_playlist(St(st): St<State>, Path(p): Path<HashMap<String, String>>) -> Response {
    let Some(id) = Gid::parse(arg(&p, "playlistId")).map(|g| g.to_string()) else {
        return not_found();
    };
    match lists_of(&st, Kind::Playlist)
        .into_iter()
        .find(|l| l.id == id)
    {
        Some(l) => json_out(
            &st,
            &json!({"OpenAccess": false, "Shares": [], "ItemIds": l.items.iter().map(|e| &e.item).collect::<Vec<_>>()}),
        ),
        None => not_found(),
    }
}

/// `POST /Playlists/{id}`: rename and/or replace the items (an item already in the list keeps its `PlaylistItemId`).
async fn update_playlist(
    St(st): St<State>,
    Path(p): Path<HashMap<String, String>>,
    uri: Uri,
    body: Bytes,
) -> Response {
    let r = req(&q_of(&uri), &body);
    let ids = r.ids.map(|i| valid_ids(&st, &i));
    let done = edit(&st, Kind::Playlist, arg(&p, "playlistId"), |l, seq| {
        if let Some(n) = r.name {
            l.name = n;
        }
        if let Some(ids) = ids {
            let mut old = std::mem::take(&mut l.items);
            for i in ids.into_iter().take(MAX_ITEMS) {
                let e = match old.iter().position(|e| e.item == i) {
                    Some(at) => old.remove(at),
                    None => Ent {
                        entry: fresh(seq, "entry"),
                        item: i,
                    },
                };
                l.items.push(e);
            }
        }
    });
    if done.is_some() {
        no_content()
    } else {
        not_found()
    }
}

/// `GET /Playlists/{id}/Items`
async fn playlist_items(
    St(st): St<State>,
    Path(p): Path<HashMap<String, String>>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let Some(id) = Gid::parse(arg(&p, "playlistId")).map(|g| g.to_string()) else {
        return not_found();
    };
    let Some(l) = lists_of(&st, Kind::Playlist)
        .into_iter()
        .find(|l| l.id == id)
    else {
        return not_found();
    };
    let q = q_of(&uri);
    let (start, limit) = (
        q.usize("StartIndex").unwrap_or(0),
        q.usize("Limit").unwrap_or(MAX_PAGE).min(MAX_PAGE),
    );
    let v = resolve(
        &st,
        Kind::Playlist,
        &l,
        client_token(&headers, &uri).as_deref(),
        start,
        limit,
    )
    .await;
    json_out(&st, &page_of(v, l.items.len(), start))
}

/// `POST /Playlists/{id}/Items?ids=`
async fn add_items(
    St(st): St<State>,
    Path(p): Path<HashMap<String, String>>,
    uri: Uri,
) -> Response {
    let ids = valid_ids(&st, &q_of(&uri).csv("ids"));
    match edit(&st, Kind::Playlist, arg(&p, "playlistId"), |l, seq| {
        push(l, seq, ids)
    }) {
        Some(()) => no_content(),
        None => not_found(),
    }
}

/// `DELETE /Playlists/{id}/Items?entryIds=`
async fn remove_items(
    St(st): St<State>,
    Path(p): Path<HashMap<String, String>>,
    uri: Uri,
) -> Response {
    let gone = canon(&q_of(&uri).csv("entryIds"));
    match edit(&st, Kind::Playlist, arg(&p, "playlistId"), |l, _| {
        l.items.retain(|e| !gone.contains(&e.entry))
    }) {
        Some(()) => no_content(),
        None => not_found(),
    }
}

/// `POST /Playlists/{id}/Items/{itemId}/Move/{newIndex}`: `itemId` is the `PlaylistItemId` (an item id is taken too, its first entry).
async fn move_item(St(st): St<State>, Path(p): Path<HashMap<String, String>>) -> Response {
    let (Some(who), Ok(to)) = (
        Gid::parse(arg(&p, "itemId")).map(|g| g.to_string()),
        arg(&p, "newIndex").parse::<usize>(),
    ) else {
        return status_json(StatusCode::BAD_REQUEST, "Bad playlist item or index");
    };
    let done = edit(&st, Kind::Playlist, arg(&p, "playlistId"), |l, _| {
        let at = l
            .items
            .iter()
            .position(|e| e.entry == who)
            .or_else(|| l.items.iter().position(|e| e.item == who))?;
        let e = l.items.remove(at);
        l.items.insert(to.min(l.items.len()), e);
        Some(())
    });
    if done.flatten().is_some() {
        no_content()
    } else {
        not_found()
    }
}

/// `GET /Playlists/{id}/Users` and `/Users/{userId}`: every playlist is its owner's alone, so nobody else is listed (jellyfin-web asks on every playlist page).
async fn playlist_users(St(st): St<State>, Path(p): Path<HashMap<String, String>>) -> Response {
    let id = Gid::parse(arg(&p, "playlistId")).map(|g| g.to_string());
    if !id.is_some_and(|id| lookup(&st, &id).is_some_and(|(k, _)| k == Kind::Playlist)) {
        return not_found();
    }
    match p.get("userId") {
        Some(u) => json_out(&st, &json!({"UserId": u, "CanEdit": true})),
        None => json_out(&st, &json!([])),
    }
}

pub fn routes(r: Routes) -> Routes {
    r.add("/Playlists", Access::Auth, post(create_playlist))
        .add(
            "/Playlists/{playlistId}/Users",
            Access::Auth,
            get(playlist_users),
        )
        .add(
            "/Playlists/{playlistId}/Users/{userId}",
            Access::Auth,
            get(playlist_users),
        )
        .add(
            "/Playlists/{playlistId}",
            Access::Auth,
            get(get_playlist).post(update_playlist),
        )
        .add(
            "/Playlists/{playlistId}/Items",
            Access::Auth,
            get(playlist_items).post(add_items).delete(remove_items),
        )
        .add(
            "/Playlists/{playlistId}/Items/{itemId}/Move/{newIndex}",
            Access::Auth,
            post(move_item),
        )
}
