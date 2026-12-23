//! Module `requests`: the native request list. A request names a title; approved (at once with `auto_approve`, else by an admin) it becomes a monitored title of the library module, and its status follows that title: downloading while a grab is active, available once every monitored, released unit has a file. Seerr and external Radarr / Sonarr connections stay in the app for now (follow-up in 0.7.5).
use crate::api::{ApiErr, ApiResult, ok, saved};
use crate::auth::Caller;
use crate::decide;
use crate::library::{Engine, today};
use crate::module::{ApiRouter, BoxFut, Module, Perm};
use crate::modules::library::LibSlot;
use crate::state::{Shared, now};
use axum::extract::{Path, State};
use axum::{Extension, Json};
use nocturne_core::server::{
    Event, Grab, GrabState, Library, MediaRequest, Monitor, NewRequest, NewTitle, Profile,
    RequestStatus, Title,
};
use serde_json::Value;

pub struct Requests;

impl Module for Requests {
    fn name(&self) -> &'static str {
        "requests"
    }

    fn routes(&self, r: ApiRouter) -> ApiRouter {
        // Listing and cancelling are scoped to the caller's own requests without requests.manage_all (or requests.approve for the list).
        r.get("", Perm::RequestsCreate, list)
            .post("", Perm::RequestsCreate, create)
            .delete("/{id}", Perm::RequestsCreate, cancel)
            .post("/{id}/approve", Perm::RequestsApprove, approve)
    }

    fn start<'a>(&'a self, _: &'a Shared) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn stop<'a>(&'a self, _: &'a Shared) -> BoxFut<'a, ()> {
        Box::pin(async {})
    }
}

/// The status a request shows: its own for pending or declined ones, else what its title says.
pub fn status(sh: &Shared, r: &MediaRequest) -> RequestStatus {
    let Some(t) = r.title else { return r.status };
    let Ok(Some(title)) = sh.db.get::<Title>(t) else {
        return r.status;
    };
    let grabs = sh.db.all::<Grab>().unwrap_or_default();
    if grabs
        .iter()
        .any(|g| g.title == t && g.state == GrabState::Downloading)
    {
        return RequestStatus::Downloading;
    }
    let units = Engine::units_of(sh, t).unwrap_or_default();
    let today = today();
    let wanted: Vec<_> = units
        .iter()
        .filter(|u| u.monitored && !u.owned_elsewhere && decide::released(u, &today))
        .collect();
    if !wanted.is_empty()
        && wanted
            .iter()
            .all(|u| u.file.is_some() || crate::library::on_source(sh, &title, u))
    {
        RequestStatus::Available
    } else {
        RequestStatus::Approved
    }
}

/// The caller asked for it (requests from before user ids match by name).
fn mine(c: &Caller, r: &MediaRequest) -> bool {
    match c.user() {
        Some(u) if r.user != 0 => r.user == u,
        _ => r.requested_by.eq_ignore_ascii_case(c.name()),
    }
}

async fn list(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
) -> ApiResult<Vec<MediaRequest>> {
    let every = c.has(Perm::RequestsManageAll) || c.has(Perm::RequestsApprove);
    let mut all: Vec<MediaRequest> = sh.db.all()?;
    all.retain(|r| every || mine(&c, r));
    for r in &mut all {
        r.status = status(&sh, r);
    }
    all.sort_by_key(|r| std::cmp::Reverse(r.id));
    Ok(Json(all))
}

/// Make the request's title in the library module.
async fn to_title(
    sh: &Shared,
    r: &mut MediaRequest,
    lib: Option<u64>,
    prof: Option<u64>,
) -> Result<(), ApiErr> {
    let e = sh.ext::<LibSlot>().get()?;
    let lib = match lib {
        Some(l) => l,
        None => {
            sh.db
                .all::<Library>()?
                .into_iter()
                .find(|l| l.kind == r.kind)
                .ok_or_else(|| {
                    ApiErr::conflict("add a library folder for this kind of media first")
                })?
                .id
        }
    };
    let prof = match prof {
        Some(p) => p,
        None => {
            sh.db
                .all::<Profile>()?
                .into_iter()
                .find(|p| p.kind == r.kind)
                .ok_or_else(|| {
                    ApiErr::conflict("add a quality profile for this kind of media first")
                })?
                .id
        }
    };
    let monitor = if r.seasons.is_empty() {
        Monitor::All
    } else {
        Monitor::Seasons(r.seasons.clone())
    };
    let id = e
        .add_title(
            sh,
            NewTitle {
                kind: r.kind,
                name: r.name.clone(),
                year: r.year,
                ids: r.ids.clone(),
                profile: prof,
                library: lib,
                monitor,
                search: true,
            },
        )
        .await;
    let id = match id {
        Ok(id) => id,
        // Already monitored: link the request to that title.
        Err(m) if m.starts_with("already monitored (title ") => m
            .trim_start_matches("already monitored (title ")
            .trim_end_matches(')')
            .parse()
            .map_err(|_| ApiErr::bad(m.clone()))?,
        Err(m) => return Err(ApiErr::bad(m)),
    };
    r.title = Some(id);
    r.status = RequestStatus::Approved;
    Ok(())
}

async fn create(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(n): Json<NewRequest>,
) -> ApiResult<Value> {
    if n.name.trim().is_empty() {
        return Err(ApiErr::bad("name the title"));
    }
    let mut r = MediaRequest {
        id: 0,
        kind: n.kind,
        name: n.name.trim().into(),
        year: n.year,
        ids: n.ids,
        seasons: n.seasons,
        requested_by: c.name().into(),
        user: c.user().unwrap_or(0),
        created: now(),
        status: RequestStatus::Pending,
        title: None,
    };
    // The user's quota: requests per 7 days.
    if let Some(u) = c.user()
        && let Some(q) = sh
            .db
            .get::<crate::auth::UserRec>(u)?
            .and_then(|u| u.request_quota)
    {
        let since = now().saturating_sub(7 * 86_400);
        let used = sh
            .db
            .all::<MediaRequest>()?
            .iter()
            .filter(|x| mine(&c, x) && x.created >= since)
            .count();
        if used as u32 >= q {
            return Err(ApiErr::forbidden(format!(
                "your request limit is {q} per week; try again later"
            )));
        }
    }
    let cfg = sh.cfg();
    // Nothing is approved by itself while the master switch (`[library] auto_search`) is off.
    let auto =
        cfg.library.auto_search && (cfg.requests.auto_approve || c.has(Perm::RequestsAutoApprove));
    if auto {
        to_title(&sh, &mut r, n.library, n.profile).await?;
    }
    let id = sh.db.put(&mut r)?;
    sh.publish(Event::Request(id));
    crate::activity::record(
        &sh,
        "request",
        &c,
        format!(
            "asked for {}{}",
            r.name,
            if auto { " (approved at once)" } else { "" }
        ),
    );
    if auto {
        crate::notify::send(
            &sh,
            "request_approved",
            &format!("Request approved: {}", r.name),
        );
    }
    saved(id)
}

async fn cancel(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<u64>,
) -> ApiResult<Value> {
    let r = sh
        .db
        .get::<MediaRequest>(id)?
        .filter(|r| c.has(Perm::RequestsManageAll) || mine(&c, r))
        .ok_or_else(ApiErr::not_found)?;
    sh.db.delete::<MediaRequest>(&[id])?;
    sh.publish(Event::Request(id));
    crate::activity::record(
        &sh,
        "request",
        &c,
        format!("cancelled the request for {}", r.name),
    );
    ok()
}

async fn approve(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<u64>,
) -> ApiResult<Value> {
    let mut r = sh
        .db
        .get::<MediaRequest>(id)?
        .ok_or_else(ApiErr::not_found)?;
    if r.title.is_none() {
        to_title(&sh, &mut r, None, None).await?;
        sh.db.put(&mut r)?;
        sh.publish(Event::Request(id));
        crate::activity::record(
            &sh,
            "request",
            &c,
            format!("approved the request for {}", r.name),
        );
        crate::notify::send(
            &sh,
            "request_approved",
            &format!("Request approved: {} (asked by {})", r.name, r.requested_by),
        );
    }
    ok()
}
