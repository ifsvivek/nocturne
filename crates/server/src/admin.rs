//! The administration routes: users, roles and permissions, invites, devices, activity, scheduled tasks, backup and restore, notifications and server information (docs/api/openapi.yaml). Every change is recorded in the activity log.
//!
//! Guard rails ([`may_manage`], [`owners_left`]): only an owner manages owners; managing someone who can manage users needs `users.manage_admins`; nobody grants permissions they do not have; nobody removes their own `users.manage` or disables or deletes themselves; there is always one enabled owner.
use crate::activity::{self, ActivityRec};
use crate::api::{ApiErr, ApiResult, Peer, ok, saved};
use crate::auth::{self, Caller, LibAccess, RoleRec, TokenKind, TokenRec, UserRec};
use crate::module::ApiRouter;
use crate::notify::{self, NotifyRec};
use crate::perm::{Need, OWNER, Perm, Perms};
use crate::rec;
use crate::state::{Shared, now};
use axum::extract::{Path, Query, State};
use axum::http::HeaderMap;
use axum::{Extension, Json};
use nocturne_core::server::{Event, HistoryEvent, Job, Title};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

pub fn routes(r: ApiRouter) -> ApiRouter {
    use Need::{Public, SignedIn};
    use Perm::*;
    r.get("/permissions", SignedIn, permissions)
        .get("/roles", UsersManage, list_roles)
        .post("/roles", RolesManage, create_role)
        .put("/roles/{key}", RolesManage, put_role)
        .delete("/roles/{key}", RolesManage, delete_role)
        .get("/users", UsersManage, list_users)
        .post("/users", UsersManage, create_user)
        .get("/users/access", UsersManage, access_options)
        .get("/users/{id}", UsersManage, get_user)
        .put("/users/{id}", UsersManage, put_user)
        .delete("/users/{id}", UsersManage, delete_user)
        .post("/users/{id}/password", UsersManage, reset_password)
        .post("/users/{id}/signout", UsersManage, sign_out_user)
        .get("/invites", UsersManage, list_invites)
        .post("/invites", UsersManage, create_invite)
        .delete("/invites/{id}", UsersManage, delete_invite)
        .get("/invite/{token}", Public, show_invite)
        .post("/invite/{token}", Public, accept_invite)
        .get("/devices", SignedIn, devices)
        .delete("/devices/{id}", SignedIn, revoke_device)
        .get("/activity", SignedIn, list_activity)
        .get("/tasks", TasksRun, tasks)
        .post("/tasks/{id}/run", TasksRun, run_task)
        .get("/backup", ServerBackup, backup)
        .post_large("/backup/restore", ServerBackup, restore)
        .post_large("/setup/restore", Public, setup_restore)
        .get("/notifications", NotificationsManage, list_notify)
        .post("/notifications", NotificationsManage, create_notify)
        .put("/notifications/{id}", NotificationsManage, put_notify)
        .delete("/notifications/{id}", NotificationsManage, delete_notify)
        .post("/notifications/{id}/test", NotificationsManage, test_notify)
        .get("/info", ServerSettings, info)
}

// ---------------------------------------------------------------- permissions and roles

async fn permissions() -> Json<Value> {
    Json(json!({
        "groups": crate::perm::GROUPS,
        "permissions": crate::perm::catalogue(),
    }))
}

#[derive(Serialize)]
struct RoleView {
    key: String,
    name: String,
    description: String,
    permissions: Vec<String>,
    builtin: bool,
    editable: bool,
    members: usize,
}

fn role_view(r: &RoleRec, users: &[UserRec]) -> RoleView {
    RoleView {
        key: r.key.clone(),
        name: r.name.clone(),
        description: r.description.clone(),
        permissions: r.perms().ids(),
        builtin: r.builtin,
        editable: r.key != OWNER,
        members: users.iter().filter(|u| u.roles().contains(&r.key)).count(),
    }
}

/// Built-in roles in their fixed order, then custom ones by name.
fn sorted_roles(sh: &Shared) -> Vec<RoleRec> {
    let order: Vec<&str> = crate::perm::builtin().iter().map(|b| b.0).collect();
    let mut v = auth::roles(sh);
    v.sort_by_key(|r| {
        (
            order.iter().position(|k| *k == r.key).unwrap_or(usize::MAX),
            r.name.to_lowercase(),
        )
    });
    v
}

async fn list_roles(State(sh): State<Shared>) -> ApiResult<Vec<RoleView>> {
    let users = sh.db.all::<UserRec>()?;
    Ok(Json(
        sorted_roles(&sh)
            .iter()
            .map(|r| role_view(r, &users))
            .collect(),
    ))
}

#[derive(Deserialize)]
struct RoleBody {
    name: String,
    #[serde(default)]
    description: String,
    permissions: Vec<String>,
}

fn find_role(sh: &Shared, key: &str) -> Result<RoleRec, ApiErr> {
    auth::roles(sh)
        .into_iter()
        .find(|r| r.key == key)
        .ok_or_else(ApiErr::not_found)
}

/// The permissions of a role body: known ids only, none the caller lacks.
fn role_perms(c: &Caller, b: &RoleBody) -> Result<Perms, ApiErr> {
    if let Some(bad) = b
        .permissions
        .iter()
        .find(|p| crate::perm::Perm::parse(p).is_none())
    {
        return Err(ApiErr::bad(format!("unknown permission {bad}")));
    }
    let p = Perms::parse(&b.permissions);
    if !c.owner() && !c.perms().contains(p) {
        return Err(ApiErr::forbidden(
            "a role cannot have permissions you do not have",
        ));
    }
    Ok(p)
}

fn check_role_name(sh: &Shared, name: &str, except: &str) -> Result<String, ApiErr> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 48 {
        return Err(ApiErr::bad("a role needs a name of 1 to 48 characters"));
    }
    if auth::roles(sh)
        .iter()
        .any(|r| r.key != except && r.name.eq_ignore_ascii_case(name))
    {
        return Err(ApiErr::conflict("a role with that name exists"));
    }
    Ok(name.into())
}

/// The caller's permissions if the roles were `roles` (to refuse a change that locks them out).
fn caller_perms_with(sh: &Shared, c: &Caller, roles: &[RoleRec]) -> Option<Perms> {
    let u = sh.db.get::<UserRec>(c.user()?).ok()??;
    Some(auth::perms_of(roles, &u).0)
}

fn lockout(before: Perms, after: Perms) -> Result<(), ApiErr> {
    for p in [Perm::UsersManage, Perm::RolesManage] {
        if before.has(p) && !after.has(p) {
            return Err(ApiErr::forbidden(format!(
                "this would take {} away from you; ask another administrator to do it",
                p.id()
            )));
        }
    }
    Ok(())
}

async fn create_role(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(b): Json<RoleBody>,
) -> ApiResult<Value> {
    let perms = role_perms(&c, &b)?;
    let name = check_role_name(&sh, &b.name, "")?;
    let mut r = RoleRec {
        id: 0,
        key: String::new(),
        name,
        description: b.description.trim().chars().take(300).collect(),
        perms: perms.ids(),
        builtin: false,
    };
    sh.db.put(&mut r)?;
    r.key = format!("custom-{}", r.id);
    sh.db.put(&mut r)?;
    activity::record(&sh, "role", &c, format!("created the role {}", r.name));
    Ok(Json(json!({"key": r.key})))
}

async fn put_role(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(key): Path<String>,
    Json(b): Json<RoleBody>,
) -> ApiResult<Value> {
    let mut r = find_role(&sh, &key)?;
    if r.key == OWNER {
        return Err(ApiErr::forbidden("the Owner role cannot be changed"));
    }
    let perms = role_perms(&c, &b)?;
    // Taking permissions out of a role is giving less: allowed only for what the caller could give.
    if !c.owner() && !c.perms().contains(r.perms()) {
        return Err(ApiErr::forbidden(
            "this role has permissions you do not have",
        ));
    }
    r.name = check_role_name(&sh, &b.name, &r.key)?;
    r.description = b.description.trim().chars().take(300).collect();
    let before = r.perms();
    r.perms = perms.ids();
    if !c.owner() {
        let mut all = auth::roles(&sh);
        let before_me = caller_perms_with(&sh, &c, &all);
        for x in all.iter_mut().filter(|x| x.key == r.key) {
            *x = r.clone();
        }
        if let (Some(b4), Some(after)) = (before_me, caller_perms_with(&sh, &c, &all)) {
            lockout(b4, after)?;
        }
    }
    sh.db.put(&mut r)?;
    let (added, removed) = (
        perms
            .list()
            .into_iter()
            .filter(|p| !before.has(*p))
            .map(|p| p.id())
            .collect::<Vec<_>>(),
        before
            .list()
            .into_iter()
            .filter(|p| !perms.has(*p))
            .map(|p| p.id())
            .collect::<Vec<_>>(),
    );
    activity::record(
        &sh,
        "role",
        &c,
        format!(
            "changed the role {}{}{}",
            r.name,
            if added.is_empty() {
                String::new()
            } else {
                format!("; added {}", added.join(", "))
            },
            if removed.is_empty() {
                String::new()
            } else {
                format!("; removed {}", removed.join(", "))
            },
        ),
    );
    ok()
}

async fn delete_role(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(key): Path<String>,
) -> ApiResult<Value> {
    let r = find_role(&sh, &key)?;
    if r.builtin {
        return Err(ApiErr::forbidden("built-in roles cannot be deleted"));
    }
    let n = sh
        .db
        .all::<UserRec>()?
        .iter()
        .filter(|u| u.roles().contains(&r.key))
        .count();
    if n > 0 {
        return Err(ApiErr::conflict(format!(
            "{n} user(s) have this role; give them another role first"
        )));
    }
    sh.db.delete::<RoleRec>(&[r.id])?;
    activity::record(&sh, "role", &c, format!("deleted the role {}", r.name));
    ok()
}

// ---------------------------------------------------------------- users

#[derive(Serialize)]
pub struct UserView {
    id: u64,
    name: String,
    roles: Vec<String>,
    permissions: Vec<String>,
    owner: bool,
    disabled: bool,
    created: u64,
    last_login: u64,
    access: LibAccess,
    max_age: Option<u32>,
    /// In effect (the user's choice or the default for their roles and limit).
    allow_unrated: bool,
    blocked_tags: Vec<String>,
    allowed_tags: Vec<String>,
    request_quota: Option<u32>,
    /// Sessions, API keys and Jellyfin devices.
    devices: usize,
    /// The id Jellyfin apps see.
    jellyfin_id: String,
}

fn user_view(sh: &Shared, roles: &[RoleRec], u: &UserRec, devs: &[Device]) -> UserView {
    let (p, owner) = auth::perms_of(roles, u);
    UserView {
        id: u.id,
        name: u.name.clone(),
        roles: u.roles(),
        permissions: p.ids(),
        owner,
        disabled: u.disabled,
        created: u.created,
        last_login: u.last_login,
        access: u.access.clone(),
        max_age: u.max_age,
        allow_unrated: u.allows_unrated(),
        blocked_tags: u.blocked_tags.clone(),
        allowed_tags: u.allowed_tags.clone(),
        request_quota: u.request_quota,
        devices: devs.iter().filter(|d| d.user_id == u.id).count(),
        jellyfin_id: {
            let _ = sh;
            u.gw_id.clone()
        },
    }
}

async fn list_users(State(sh): State<Shared>) -> ApiResult<Vec<UserView>> {
    let roles = auth::roles(&sh);
    let devs = all_devices(&sh);
    let mut v: Vec<UserView> = sh
        .db
        .all::<UserRec>()?
        .iter()
        .map(|u| user_view(&sh, &roles, u, &devs))
        .collect();
    v.sort_by_key(|u| u.name.to_lowercase());
    Ok(Json(v))
}

async fn get_user(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<UserView> {
    let u = sh.db.get::<UserRec>(id)?.ok_or_else(ApiErr::not_found)?;
    Ok(Json(user_view(
        &sh,
        &auth::roles(&sh),
        &u,
        &all_devices(&sh),
    )))
}

/// May the caller manage a user with these permissions?
pub fn may_manage(c: &Caller, perms: Perms, owner: bool) -> Result<(), ApiErr> {
    if owner && !c.owner() {
        return Err(ApiErr::forbidden("only an owner manages owners"));
    }
    if perms.has(Perm::UsersManage) && !c.has(Perm::UsersManageAdmins) {
        return Err(ApiErr::forbidden(
            "managing someone who can manage users needs users.manage_admins",
        ));
    }
    if !c.owner() && !c.perms().contains(perms) {
        return Err(ApiErr::forbidden(
            "you cannot manage someone with permissions you do not have",
        ));
    }
    Ok(())
}

/// Enabled owners after replacing `changed` (or removing it when `None`).
fn owners_left(sh: &Shared, id: u64, changed: Option<&UserRec>) -> Result<usize, ApiErr> {
    Ok(sh
        .db
        .all::<UserRec>()?
        .into_iter()
        .filter_map(|u| {
            if u.id == id {
                changed.cloned()
            } else {
                Some(u)
            }
        })
        .filter(|u| u.owner() && !u.disabled)
        .count())
}

fn check_roles(sh: &Shared, roles: &[String]) -> Result<Vec<String>, ApiErr> {
    let known = auth::roles(sh);
    if roles.is_empty() {
        return Err(ApiErr::bad("give the user at least one role"));
    }
    let mut out = vec![];
    for r in roles {
        if !known.iter().any(|k| &k.key == r) {
            return Err(ApiErr::bad(format!("unknown role {r}")));
        }
        if !out.contains(r) {
            out.push(r.clone());
        }
    }
    Ok(out)
}

#[derive(Deserialize)]
struct NewUser {
    name: String,
    password: String,
    #[serde(default)]
    roles: Vec<String>,
    #[serde(default)]
    access: Option<LibAccess>,
    #[serde(default)]
    max_age: Option<u32>,
    #[serde(default)]
    allow_unrated: Option<bool>,
    #[serde(default)]
    blocked_tags: Vec<String>,
    #[serde(default)]
    allowed_tags: Vec<String>,
    #[serde(default)]
    request_quota: Option<u32>,
}

async fn create_user(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(b): Json<NewUser>,
) -> ApiResult<Value> {
    let roles = check_roles(&sh, if b.roles.is_empty() { &[] } else { &b.roles })
        .or_else(|_| check_roles(&sh, &[crate::perm::MEMBER.to_string()]))?;
    let probe = UserRec {
        roles: roles.clone(),
        ..blank()
    };
    let (p, owner) = auth::perms_of(&auth::roles(&sh), &probe);
    may_manage(&c, p, owner)?;
    let mut u = auth::create_user(&sh, &b.name, &b.password, roles).await?;
    u.access = b.access.unwrap_or_default();
    u.max_age = b.max_age;
    u.allow_unrated = b.allow_unrated;
    u.blocked_tags = auth::clean_tags(&b.blocked_tags);
    u.allowed_tags = auth::clean_tags(&b.allowed_tags);
    u.request_quota = b.request_quota;
    auth::save_user(&sh, &mut u)?;
    activity::record(
        &sh,
        "user",
        &c,
        format!("created the user {} ({})", u.name, u.roles.join(", ")),
    );
    saved(u.id)
}

fn blank() -> UserRec {
    UserRec {
        id: 0,
        name: String::new(),
        hash: String::new(),
        legacy_admin: false,
        created: 0,
        roles: vec![],
        disabled: false,
        gw_id: String::new(),
        access: LibAccess::default(),
        max_age: None,
        allow_unrated: None,
        blocked_tags: vec![],
        allowed_tags: vec![],
        request_quota: None,
        last_login: 0,
    }
}

#[derive(Deserialize)]
struct UserPatch {
    name: Option<String>,
    roles: Option<Vec<String>>,
    disabled: Option<bool>,
    access: Option<LibAccess>,
    /// `null` removes the limit; absent leaves it.
    #[serde(default, deserialize_with = "some")]
    max_age: Option<Option<u32>>,
    /// `null` returns to the default for the user's roles and limit.
    #[serde(default, deserialize_with = "some")]
    allow_unrated: Option<Option<bool>>,
    /// The whole list; absent leaves it.
    blocked_tags: Option<Vec<String>>,
    allowed_tags: Option<Vec<String>>,
    #[serde(default, deserialize_with = "some")]
    request_quota: Option<Option<u32>>,
}

fn some<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

async fn put_user(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<u64>,
    Json(b): Json<UserPatch>,
) -> ApiResult<Value> {
    let roles = auth::roles(&sh);
    let cur = sh.db.get::<UserRec>(id)?.ok_or_else(ApiErr::not_found)?;
    let (p0, o0) = auth::perms_of(&roles, &cur);
    may_manage(&c, p0, o0)?;
    let mut u = cur.clone();
    let mut what = vec![];
    if let Some(n) = &b.name {
        u.name = auth::check_name(&sh, n, id)?;
        if u.name != cur.name {
            what.push(format!("renamed to {}", u.name));
        }
    }
    if let Some(r) = &b.roles {
        u.roles = check_roles(&sh, r)?;
        if u.roles != cur.roles() {
            what.push(format!("roles {}", u.roles.join(", ")));
        }
    }
    if let Some(d) = b.disabled {
        if d && c.user() == Some(id) {
            return Err(ApiErr::forbidden("you cannot disable yourself"));
        }
        if d != cur.disabled {
            what.push(if d {
                "disabled".into()
            } else {
                "enabled".into()
            });
        }
        u.disabled = d;
    }
    if let Some(a) = b.access {
        if a != cur.access {
            what.push("library access".into());
        }
        u.access = a;
    }
    if let Some(m) = b.max_age {
        if m != cur.max_age {
            what.push(match m {
                Some(m) => format!("parental limit {m}"),
                None => "no parental limit".into(),
            });
        }
        u.max_age = m;
    }
    if let Some(a) = b.allow_unrated {
        u.allow_unrated = a;
        if u.allows_unrated() != cur.allows_unrated() {
            what.push(if u.allows_unrated() {
                "unrated items allowed".into()
            } else {
                "unrated items hidden".into()
            });
        }
    }
    for (new, cur, mine, label) in [
        (
            &b.blocked_tags,
            &cur.blocked_tags,
            &mut u.blocked_tags,
            "blocked tags",
        ),
        (
            &b.allowed_tags,
            &cur.allowed_tags,
            &mut u.allowed_tags,
            "allowed tags",
        ),
    ] {
        if let Some(t) = new {
            *mine = auth::clean_tags(t);
            if mine != cur {
                what.push(label.into());
            }
        }
    }
    if let Some(q) = b.request_quota {
        u.request_quota = q;
    }
    let (p1, o1) = auth::perms_of(&roles, &u);
    may_manage(&c, p1, o1)?;
    if c.user() == Some(id) {
        lockout(p0, p1)?;
    }
    if owners_left(&sh, id, Some(&u))? == 0 {
        return Err(ApiErr::forbidden("there must always be one enabled owner"));
    }
    auth::save_user(&sh, &mut u)?;
    if u.disabled && !cur.disabled {
        crate::api::signed_out_everywhere(&sh, id, 0)?;
        auth::revoke_user(&sh, id, None)?;
        crate::modules::gateway::revoke_user_devices(&sh, &u.gw_id, true);
    }
    activity::record(
        &sh,
        "user",
        &c,
        format!(
            "changed the user {}{}",
            u.name,
            if what.is_empty() {
                String::new()
            } else {
                format!(": {}", what.join("; "))
            }
        ),
    );
    ok()
}

async fn delete_user(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<u64>,
) -> ApiResult<Value> {
    let u = sh.db.get::<UserRec>(id)?.ok_or_else(ApiErr::not_found)?;
    let (p, o) = auth::perms_of(&auth::roles(&sh), &u);
    may_manage(&c, p, o)?;
    if c.user() == Some(id) {
        return Err(ApiErr::forbidden("you cannot delete yourself"));
    }
    if owners_left(&sh, id, None)? == 0 {
        return Err(ApiErr::forbidden("the last owner cannot be deleted"));
    }
    auth::revoke_user(&sh, id, None)?;
    crate::modules::gateway::revoke_user_devices(&sh, &u.gw_id, true);
    sh.db.delete::<UserRec>(&[id])?;
    activity::record(&sh, "user", &c, format!("deleted the user {}", u.name));
    ok()
}

#[derive(Deserialize)]
struct NewPassword {
    password: String,
}

/// Set a user's password (an admin resetting it); signs them out everywhere.
async fn reset_password(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<u64>,
    Json(b): Json<NewPassword>,
) -> ApiResult<Value> {
    let u = sh.db.get::<UserRec>(id)?.ok_or_else(ApiErr::not_found)?;
    let (p, o) = auth::perms_of(&auth::roles(&sh), &u);
    may_manage(&c, p, o)?;
    auth::set_password(&sh, id, &b.password).await?;
    crate::api::signed_out_everywhere(&sh, id, 0)?;
    activity::record(&sh, "user", &c, format!("reset the password of {}", u.name));
    ok()
}

/// Sign a user out of every session and Jellyfin app (API keys stay).
async fn sign_out_user(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<u64>,
) -> ApiResult<Value> {
    let u = sh.db.get::<UserRec>(id)?.ok_or_else(ApiErr::not_found)?;
    let (p, o) = auth::perms_of(&auth::roles(&sh), &u);
    may_manage(&c, p, o)?;
    let keep = match &c {
        Caller::User { user, token, .. } if *user == id => *token,
        _ => 0,
    };
    crate::api::signed_out_everywhere(&sh, id, keep)?;
    activity::record(
        &sh,
        "device",
        &c,
        format!("signed {} out everywhere", u.name),
    );
    ok()
}

/// What library access can name: the library manager's folders, the Jellyfin sources and the gateway's folders.
async fn access_options(State(sh): State<Shared>) -> ApiResult<Value> {
    let libs: Vec<Value> = sh
        .db
        .all::<nocturne_core::server::Library>()?
        .into_iter()
        .map(|l| json!({"id": l.id, "name": l.name, "kind": l.kind}))
        .collect();
    let sources: Vec<Value> = sh
        .db
        .all::<crate::modules::sources::SourceRec>()?
        .into_iter()
        .map(|s| json!({"id": s.id, "name": s.label, "kind": s.kind}))
        .collect();
    let gw: crate::modules::gateway::GatewayCfg = sh.cfg().section("gateway");
    let folders: Vec<Value> = gw
        .local
        .iter()
        .map(|l| json!({"id": l.id, "name": l.label}))
        .collect();
    Ok(Json(
        json!({"libraries": libs, "sources": sources, "folders": folders}),
    ))
}

// ---------------------------------------------------------------- invites

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InviteRec {
    pub id: u64,
    /// SHA-256 of the invite token.
    pub hash: String,
    pub roles: Vec<String>,
    #[serde(default)]
    pub access: LibAccess,
    #[serde(default)]
    pub max_age: Option<u32>,
    #[serde(default)]
    pub request_quota: Option<u32>,
    pub expires: u64,
    pub created_by: String,
    pub created: u64,
    #[serde(default)]
    pub note: String,
}

rec!(InviteRec, "invites");

#[derive(Deserialize)]
struct NewInvite {
    #[serde(default)]
    roles: Vec<String>,
    #[serde(default)]
    access: Option<LibAccess>,
    #[serde(default)]
    max_age: Option<u32>,
    #[serde(default)]
    request_quota: Option<u32>,
    /// Hours until it expires (1 to 720, default 72).
    #[serde(default)]
    hours: Option<u64>,
    #[serde(default)]
    note: String,
}

fn invite_view(i: &InviteRec) -> Value {
    json!({"id": i.id, "roles": i.roles, "access": i.access, "max_age": i.max_age, "request_quota": i.request_quota,
        "expires": i.expires, "created_by": i.created_by, "created": i.created, "note": i.note})
}

fn live_invites(sh: &Shared) -> Result<Vec<InviteRec>, ApiErr> {
    let (live, old): (Vec<_>, Vec<_>) = sh
        .db
        .all::<InviteRec>()?
        .into_iter()
        .partition(|i| i.expires > now());
    if !old.is_empty() {
        sh.db
            .delete::<InviteRec>(&old.iter().map(|i| i.id).collect::<Vec<_>>())?;
    }
    Ok(live)
}

async fn list_invites(State(sh): State<Shared>) -> ApiResult<Vec<Value>> {
    Ok(Json(live_invites(&sh)?.iter().map(invite_view).collect()))
}

async fn create_invite(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(b): Json<NewInvite>,
) -> ApiResult<Value> {
    let roles = if b.roles.is_empty() {
        vec![crate::perm::MEMBER.to_string()]
    } else {
        check_roles(&sh, &b.roles)?
    };
    let probe = UserRec {
        roles: roles.clone(),
        ..blank()
    };
    let (p, o) = auth::perms_of(&auth::roles(&sh), &probe);
    may_manage(&c, p, o)?;
    if live_invites(&sh)?.len() >= 100 {
        return Err(ApiErr::conflict("at most 100 open invites"));
    }
    let token = auth::random_hex();
    let mut i = InviteRec {
        id: 0,
        hash: auth::sha256_hex(&token),
        roles,
        access: b.access.unwrap_or_default(),
        max_age: b.max_age,
        request_quota: b.request_quota,
        expires: now() + b.hours.unwrap_or(72).clamp(1, 720) * 3600,
        created_by: c.name().into(),
        created: now(),
        note: b.note.trim().chars().take(100).collect(),
    };
    sh.db.put(&mut i)?;
    activity::record(
        &sh,
        "invite",
        &c,
        format!("created an invite ({})", i.roles.join(", ")),
    );
    Ok(Json(json!({
        "id": i.id, "token": token, "expires": i.expires,
        "path": format!("/invite?token={token}"),
    })))
}

async fn delete_invite(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<u64>,
) -> ApiResult<Value> {
    sh.db.get::<InviteRec>(id)?.ok_or_else(ApiErr::not_found)?;
    sh.db.delete::<InviteRec>(&[id])?;
    activity::record(&sh, "invite", &c, "withdrew an invite");
    ok()
}

fn find_invite(sh: &Shared, token: &str) -> Result<InviteRec, ApiErr> {
    let h = auth::sha256_hex(token.trim());
    live_invites(sh)?
        .into_iter()
        .find(|i| i.hash == h)
        .ok_or_else(ApiErr::not_found)
}

async fn show_invite(State(sh): State<Shared>, Path(token): Path<String>) -> ApiResult<Value> {
    let i = find_invite(&sh, &token)?;
    let names: Vec<String> = auth::roles(&sh)
        .into_iter()
        .filter(|r| i.roles.contains(&r.key))
        .map(|r| r.name)
        .collect();
    Ok(Json(json!({"roles": names, "expires": i.expires})))
}

#[derive(Deserialize)]
struct Accept {
    username: String,
    password: String,
}

/// The invitee chooses their own name and password; the invite is used up.
async fn accept_invite(
    State(sh): State<Shared>,
    peer: Option<Extension<Peer>>,
    h: HeaderMap,
    Path(token): Path<String>,
    Json(b): Json<Accept>,
) -> ApiResult<Value> {
    let _one = crate::api::SETUP.lock().await;
    let i = find_invite(&sh, &token)?;
    let mut u = auth::create_user(&sh, &b.username, &b.password, i.roles.clone()).await?;
    sh.db.delete::<InviteRec>(&[i.id])?;
    u.access = i.access;
    u.max_age = i.max_age;
    u.request_quota = i.request_quota;
    auth::save_user(&sh, &mut u)?;
    let ip = crate::api::client_ip(&sh, peer.map(|p| p.0), &h);
    activity::log(
        &sh,
        "user",
        &u.name,
        format!("joined through an invite from {}", i.created_by),
        &ip.to_string(),
    );
    crate::api::login_result(&sh, &u, &crate::api::client_name(&h))
}

// ---------------------------------------------------------------- devices

/// One way a user is signed in: a dashboard/API session, an API key, or a Jellyfin app through the gateway.
#[derive(Clone, Serialize)]
pub struct Device {
    /// `s<n>` session, `k<n>` API key, `g<id>` gateway device or key.
    id: String,
    kind: &'static str,
    user_id: u64,
    user_name: String,
    client: String,
    device: String,
    created: u64,
    last_used: u64,
}

fn all_devices(sh: &Shared) -> Vec<Device> {
    let users = sh.db.all::<UserRec>().unwrap_or_default();
    let name = |id: u64| {
        users
            .iter()
            .find(|u| u.id == id)
            .map_or(String::new(), |u| u.name.clone())
    };
    let mut v: Vec<Device> = sh
        .db
        .all::<TokenRec>()
        .unwrap_or_default()
        .into_iter()
        .map(|t| Device {
            id: format!(
                "{}{}",
                if t.kind == TokenKind::Session {
                    's'
                } else {
                    'k'
                },
                t.id
            ),
            kind: if t.kind == TokenKind::Session {
                "session"
            } else {
                "api_key"
            },
            user_id: t.user,
            user_name: name(t.user),
            client: t.name.clone(),
            device: String::new(),
            created: t.created,
            last_used: t.last_used,
        })
        .collect();
    for d in crate::modules::gateway::devices(sh) {
        let u = users.iter().find(|u| u.gw_id == d.user);
        v.push(Device {
            id: format!("g{}", d.id),
            kind: if d.api_key {
                "jellyfin_key"
            } else {
                "jellyfin"
            },
            user_id: u.map_or(0, |u| u.id),
            user_name: u.map_or(String::new(), |u| u.name.clone()),
            client: d.client,
            device: d.device_name,
            created: d.created,
            last_used: d.last_used,
        });
    }
    v.sort_by_key(|d| std::cmp::Reverse(d.last_used));
    v
}

#[derive(Deserialize)]
struct DevQ {
    user: Option<u64>,
}

/// The caller's own devices, or (with devices.manage_all) everyone's, optionally of one user.
async fn devices(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Query(q): Query<DevQ>,
) -> ApiResult<Vec<Value>> {
    let cur = match &c {
        Caller::User { token, .. } => format!("s{token}"),
        Caller::Local => String::new(),
    };
    let only = if c.has(Perm::DevicesManageAll) {
        q.user
    } else {
        Some(c.user().unwrap_or(u64::MAX))
    };
    Ok(Json(
        all_devices(&sh)
            .into_iter()
            .filter(|d| only.is_none_or(|u| d.user_id == u))
            .map(|d| {
                let mut v = json!(d);
                v["current"] = json!(d.id == cur);
                v
            })
            .collect(),
    ))
}

async fn revoke_device(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let d = all_devices(&sh)
        .into_iter()
        .find(|d| d.id == id)
        .filter(|d| c.has(Perm::DevicesManageAll) || c.user() == Some(d.user_id))
        .ok_or_else(ApiErr::not_found)?;
    let n: u64 = id[1..].parse().unwrap_or(0);
    match &id[..1] {
        "s" => {
            auth::revoke(&sh, TokenKind::Session, n, None)?;
        }
        "k" => {
            auth::revoke(&sh, TokenKind::ApiKey, n, None)?;
        }
        _ => {
            crate::modules::gateway::revoke_device(&sh, &id[1..]);
        }
    }
    activity::record(
        &sh,
        "device",
        &c,
        format!(
            "signed out {} of {}",
            if d.device.is_empty() {
                &d.client
            } else {
                &d.device
            },
            d.user_name
        ),
    );
    ok()
}

// ---------------------------------------------------------------- activity

/// The log; without activity.view only the caller's own entries.
async fn list_activity(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Query(mut f): Query<activity::Filter>,
) -> ApiResult<Vec<ActivityRec>> {
    if !c.has(Perm::ActivityView) {
        f.actor = Some(c.name().to_string());
    }
    Ok(Json(activity::query(&sh, &f)))
}

// ---------------------------------------------------------------- scheduled tasks

/// Last result per task id: (when, message).
#[derive(Default)]
pub struct TaskLog(pub Mutex<HashMap<String, (u64, String)>>);

const CORE_TASKS: [(&str, &str, &str); 3] = [
    (
        "prune_activity",
        "Trim the activity log",
        "Keeps the newest 10,000 entries.",
    ),
    (
        "expire_sessions",
        "Remove idle sessions",
        "Signs out sessions unused for 30 days.",
    ),
    (
        "expire_invites",
        "Remove expired invites",
        "Deletes invites past their expiry.",
    ),
];

fn job_id(j: Job) -> String {
    serde_json::to_value(j)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

fn job_name(j: Job) -> (&'static str, &'static str) {
    match j {
        Job::RssSync => ("RSS sync", "New releases from every indexer's feed."),
        Job::LibraryScan => (
            "Scan library folders",
            "Finds new, changed and removed files in the library folders.",
        ),
        Job::MissingSearch => (
            "Search for missing",
            "Searches for monitored titles without a file.",
        ),
        Job::UpgradeSearch => (
            "Search for upgrades",
            "Searches for files below their profile's cutoff.",
        ),
        Job::RefreshMetadata => (
            "Refresh metadata",
            "Episode, album and book lists from the metadata providers.",
        ),
        Job::GenerateThumbnails => (
            "Generate thumbnails",
            "Cuts a frame from videos that have no picture: episode thumbnails and backdrops, and a picture for every chapter (uses CPU at the lowest priority).",
        ),
        Job::GenerateTrickplay => (
            "Generate trickplay",
            "Cuts scrub preview sheets from videos, one file at a time at the lowest priority. Off unless trickplay is switched on in Settings (uses a lot of CPU and disk).",
        ),
        Job::DownloadMissingSubtitles => (
            "Download missing subtitles",
            "Fetches subtitles from OpenSubtitles (your own key and login) for titles that have none in the wanted languages. Off until switched on in Settings.",
        ),
    }
}

async fn tasks(State(sh): State<Shared>) -> ApiResult<Vec<Value>> {
    let log = sh.ext::<TaskLog>();
    let log = log.0.lock().unwrap().clone();
    let last = |id: &str| log.get(id).cloned();
    let mut out = vec![];
    let lib = sh.ext::<crate::modules::library::LibSlot>().get().ok();
    for j in Job::ALL {
        let id = job_id(j);
        let (name, desc) = job_name(j);
        let info = lib
            .as_ref()
            .and_then(|e| e.jobs(&sh).into_iter().find(|i| i.job == j));
        let l = last(&id);
        out.push(json!({
            "id": id, "name": name, "description": desc, "group": "Library manager",
            "available": lib.is_some(),
            "running": info.as_ref().is_some_and(|i| i.running),
            "progress": info.as_ref().and_then(|i| i.progress),
            "last_run": info.as_ref().and_then(|i| i.last_run).or(l.as_ref().map(|x| x.0)),
            "next_run": info.as_ref().map(|i| i.next_run),
            "last_result": l.map(|x| x.1),
        }));
    }
    for (id, name, desc) in CORE_TASKS {
        let l = last(id);
        out.push(json!({
            "id": id, "name": name, "description": desc, "group": "Server",
            "available": true, "running": false,
            "last_run": l.as_ref().map(|x| x.0), "next_run": null, "last_result": l.map(|x| x.1),
        }));
    }
    Ok(Json(out))
}

fn note_task(sh: &Shared, id: &str, msg: String) {
    sh.ext::<TaskLog>()
        .0
        .lock()
        .unwrap()
        .insert(id.into(), (now(), msg));
}

async fn run_task(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let msg = match id.as_str() {
        "prune_activity" => format!("removed {} entries", activity::prune(&sh)),
        "expire_sessions" => {
            let old: Vec<u64> = auth::list(&sh, TokenKind::Session, None)?
                .iter()
                .filter(|t| now() > t.last_used + auth::SESSION_IDLE)
                .map(|t| t.id)
                .collect();
            sh.db.delete::<TokenRec>(&old)?;
            format!("removed {} sessions", old.len())
        }
        "expire_invites" => {
            let before = sh.db.all::<InviteRec>()?.len();
            format!("removed {} invites", before - live_invites(&sh)?.len())
        }
        other => {
            let j: Job = serde_json::from_value(Value::String(other.into()))
                .map_err(|_| ApiErr::not_found())?;
            let e = sh.ext::<crate::modules::library::LibSlot>().get()?;
            let sh2 = sh.clone();
            tokio::spawn(async move {
                let r = e.run_job(&sh2, j).await;
                note_task(&sh2, &job_id(j), r.err().unwrap_or_else(|| "done".into()));
            });
            activity::record(&sh, "task", &c, format!("ran {}", job_name(j).0));
            return ok();
        }
    };
    note_task(&sh, &id, msg.clone());
    activity::record(&sh, "task", &c, format!("ran {id}: {msg}"));
    Ok(Json(json!({"ok": true, "result": msg})))
}

// ---------------------------------------------------------------- backup and restore

const FORMAT: &str = "nocturne-server-backup";
/// The gateway's files that belong in a backup: ids (so apps keep their items), watched state, display settings, the legacy account file (server id). Never its tokens.
const GATEWAY_FILES: [&str; 4] = [
    "ids.json",
    "userdata.json",
    "displayprefs.json",
    "userconfig.json",
];
const GATEWAY_TEXT: [&str; 1] = ["users.toml"];

macro_rules! tables {
    ($m:ident) => {
        $m!(
            UserRec,
            RoleRec,
            ActivityRec,
            NotifyRec,
            nocturne_core::server::Library,
            nocturne_core::server::Profile,
            nocturne_arr_types::IndexerDef,
            nocturne_core::server::Title,
            nocturne_core::server::Unit,
            nocturne_core::server::Grab,
            nocturne_core::server::HistoryEntry,
            nocturne_core::server::BlockEntry,
            nocturne_core::server::MediaRequest,
            nocturne_core::server::Unmatched,
            crate::modules::sources::SourceRec,
            nocturne_storage::Root
        )
    };
}

fn dump<T: crate::db::Rec>(sh: &Shared, out: &mut serde_json::Map<String, Value>) {
    let rows = sh.db.all::<T>().unwrap_or_default();
    out.insert(T::TABLE.name().into(), json!(rows));
}

/// Replace a table with the backup's rows (ids kept) and move its id counter past them.
fn load<T: crate::db::Rec>(sh: &Shared, db: &Value) -> Result<(), String> {
    let name = T::TABLE.name();
    let mut rows: Vec<T> = match db.get(name) {
        Some(v) => serde_json::from_value(v.clone()).map_err(|e| format!("{name}: {e}"))?,
        None => vec![],
    };
    let old: Vec<u64> = sh.db.all::<T>()?.iter().map(|r| r.id()).collect();
    sh.db.delete::<T>(&old)?;
    if !rows.is_empty() {
        sh.db.put_all(&mut rows)?;
    }
    let next = rows.iter().map(|r| r.id()).max().unwrap_or(0) + 1;
    let key = format!("next:{name}");
    if sh.db.meta(&key)?.unwrap_or(1) < next {
        sh.db.set_meta(&key, next)?;
    }
    Ok(())
}

use redb::TableHandle as _;

/// The whole server as one JSON document: `server.toml`, every table but tokens and invites, and the gateway's data files. No secret: tokens, keys and passwords live in the keyring or are not kept; user password hashes are included so accounts work after a restore.
async fn backup(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let mut db = serde_json::Map::new();
    macro_rules! d { ($($t:ty),*) => { $( dump::<$t>(&sh, &mut db); )* } }
    tables!(d);
    let gwdir = crate::modules::gateway::data_dir(&sh);
    let mut gw = serde_json::Map::new();
    for f in GATEWAY_FILES {
        if let Some(v) = std::fs::read(gwdir.join(f))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        {
            gw.insert(f.into(), v);
        }
    }
    for f in GATEWAY_TEXT {
        if let Ok(t) = std::fs::read_to_string(gwdir.join(f)) {
            gw.insert(f.into(), Value::String(t));
        }
    }
    let doc = json!({
        "format": FORMAT,
        "version": 1,
        "server_version": env!("CARGO_PKG_VERSION"),
        "created": now(),
        "config": toml::to_string(&sh.cfg()).unwrap_or_default(),
        "db": db,
        "gateway": gw,
        "gateway_account_done": sh.db.meta(crate::modules::gateway::LEGACY_DONE).ok().flatten().is_some(),
    });
    activity::record(&sh, "backup", &c, "downloaded a backup");
    let name = format!("nocturne-backup-{}.json", now());
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/json".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            ),
        ],
        doc.to_string(),
    )
        .into_response()
}

async fn apply_backup(sh: &Shared, doc: &Value) -> Result<(), ApiErr> {
    if doc["format"] != FORMAT {
        return Err(ApiErr::bad("this is not a NOCTURNE server backup"));
    }
    if doc["version"].as_u64() != Some(1) {
        return Err(ApiErr::bad("this backup is from a newer NOCTURNE"));
    }
    let cfg: nocturne_core::server::ServerConfig =
        toml::from_str(doc["config"].as_str().unwrap_or(""))
            .map_err(|e| ApiErr::bad(format!("the backup's configuration: {e}")))?;
    cfg.validate()?;
    let db = &doc["db"];
    if !db["users"].as_array().is_some_and(|u| !u.is_empty()) {
        return Err(ApiErr::bad("the backup has no users"));
    }
    // The gateway keeps its files in memory: stop it while they are replaced.
    let gw_was = crate::modules::gateway::pause(sh).await;
    let gwdir = crate::modules::gateway::data_dir(sh);
    let r = (|| -> Result<(), String> {
        macro_rules! l { ($($t:ty),*) => { $( load::<$t>(sh, db)?; )* } }
        tables!(l);
        // Tokens and invites of this server would point at the wrong users now.
        let t: Vec<u64> = sh.db.all::<TokenRec>()?.iter().map(|t| t.id).collect();
        sh.db.delete::<TokenRec>(&t)?;
        let i: Vec<u64> = sh.db.all::<InviteRec>()?.iter().map(|t| t.id).collect();
        sh.db.delete::<InviteRec>(&i)?;
        if let Some(gw) = doc["gateway"].as_object() {
            crate::http::private_dir(&gwdir).map_err(|e| e.to_string())?;
            for (f, v) in gw {
                if !GATEWAY_FILES.contains(&f.as_str()) && !GATEWAY_TEXT.contains(&f.as_str()) {
                    continue;
                }
                let bytes = match v {
                    Value::String(s) if GATEWAY_TEXT.contains(&f.as_str()) => {
                        s.clone().into_bytes()
                    }
                    v => v.to_string().into_bytes(),
                };
                nocturne_gateway::config::write_private(&gwdir.join(f), &bytes)
                    .map_err(|e| e.to_string())?;
            }
        }
        // The backup's users already hold the 0.7 account if it was moved; without this the restored `users.toml` would be moved again as a new user.
        if doc["gateway_account_done"] == true {
            sh.db.set_meta(crate::modules::gateway::LEGACY_DONE, 1)?;
        }
        sh.save_cfg(cfg)?;
        auth::migrate(sh)
    })();
    sh.modules().apply(sh).await;
    if gw_was {
        crate::modules::gateway::resume(sh).await;
    }
    r.map_err(ApiErr::bad)
}

/// Replace this server's state with a backup. Everyone (the caller too) signs in again.
async fn restore(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(doc): Json<Value>,
) -> ApiResult<Value> {
    if !c.owner() {
        return Err(ApiErr::forbidden("only an owner restores a backup"));
    }
    apply_backup(&sh, &doc).await?;
    activity::record(&sh, "backup", &c, "restored a backup");
    ok()
}

#[derive(Deserialize)]
struct CodeQ {
    code: Option<String>,
}

/// Restore instead of first-run setup on a fresh server: the unix socket, or the setup code over TCP.
async fn setup_restore(
    State(sh): State<Shared>,
    peer: Option<Extension<Peer>>,
    Query(q): Query<CodeQ>,
    Json(doc): Json<Value>,
) -> ApiResult<Value> {
    let _one = crate::api::SETUP.lock().await;
    if !auth::setup_needed(&sh) {
        return Err(ApiErr::conflict(
            "this server is set up: an owner restores from Backup & restore",
        ));
    }
    crate::api::setup_allowed(&sh, peer.map(|p| p.0), q.code.as_deref())?;
    apply_backup(&sh, &doc).await?;
    let _ = std::fs::remove_file(auth::setup_code_path(&sh.paths));
    activity::log(
        &sh,
        "backup",
        "setup",
        "restored a backup on a fresh server",
        "",
    );
    ok()
}

// ---------------------------------------------------------------- notifications

#[derive(Deserialize)]
struct NotifyBody {
    name: String,
    kind: notify::Kind,
    #[serde(default)]
    events: Vec<String>,
    #[serde(default)]
    enabled: Option<bool>,
    /// Write-only: kept in the keyring. Absent on an edit keeps the old one.
    #[serde(default)]
    url: Option<String>,
}

fn notify_view(sh: &Shared, n: &NotifyRec) -> Value {
    json!({"id": n.id, "name": n.name, "kind": n.kind, "events": n.events, "enabled": n.enabled,
        "url_set": sh.secrets.get(&notify::secret_name(n.id)).is_some(),
        "last_sent": n.last_sent, "last_error": n.last_error})
}

fn check_events(ev: &[String]) -> Result<Vec<String>, ApiErr> {
    for e in ev {
        if !notify::EVENTS.iter().any(|(k, _)| k == e) {
            return Err(ApiErr::bad(format!("unknown event {e}")));
        }
    }
    Ok(ev.to_vec())
}

async fn list_notify(State(sh): State<Shared>) -> ApiResult<Value> {
    let list: Vec<Value> = sh
        .db
        .all::<NotifyRec>()?
        .iter()
        .map(|n| notify_view(&sh, n))
        .collect();
    let events: Vec<Value> = notify::EVENTS
        .iter()
        .filter(|(k, _)| *k != "test")
        .map(|(k, d)| json!({"id": k, "description": d}))
        .collect();
    Ok(Json(json!({"targets": list, "events": events})))
}

async fn create_notify(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(b): Json<NotifyBody>,
) -> ApiResult<Value> {
    let url = b.url.as_deref().ok_or("give the address")?;
    notify::check_url(url)?;
    if b.name.trim().is_empty() {
        return Err(ApiErr::bad("give it a name"));
    }
    let mut n = NotifyRec {
        id: 0,
        name: b.name.trim().chars().take(64).collect(),
        kind: b.kind,
        events: check_events(&b.events)?,
        enabled: b.enabled.unwrap_or(true),
        last_sent: 0,
        last_error: None,
    };
    let id = sh.db.put(&mut n)?;
    if let Err(e) = sh.secrets.set(&notify::secret_name(id), Some(url.trim())) {
        let _ = sh.db.delete::<NotifyRec>(&[id]);
        return Err(ApiErr::bad(format!("the keyring: {e}")));
    }
    activity::record(
        &sh,
        "notification",
        &c,
        format!("added the notification target {}", n.name),
    );
    saved(id)
}

async fn put_notify(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<u64>,
    Json(b): Json<NotifyBody>,
) -> ApiResult<Value> {
    let mut n = sh.db.get::<NotifyRec>(id)?.ok_or_else(ApiErr::not_found)?;
    if let Some(u) = b.url.as_deref().filter(|u| !u.trim().is_empty()) {
        notify::check_url(u)?;
        sh.secrets.set(&notify::secret_name(id), Some(u.trim()))?;
    }
    n.name = b.name.trim().chars().take(64).collect();
    n.kind = b.kind;
    n.events = check_events(&b.events)?;
    n.enabled = b.enabled.unwrap_or(n.enabled);
    sh.db.put(&mut n)?;
    activity::record(
        &sh,
        "notification",
        &c,
        format!("changed the notification target {}", n.name),
    );
    ok()
}

async fn delete_notify(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<u64>,
) -> ApiResult<Value> {
    let n = sh.db.get::<NotifyRec>(id)?.ok_or_else(ApiErr::not_found)?;
    sh.db.delete::<NotifyRec>(&[id])?;
    let _ = sh.secrets.set(&notify::secret_name(id), None);
    activity::record(
        &sh,
        "notification",
        &c,
        format!("removed the notification target {}", n.name),
    );
    ok()
}

async fn test_notify(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    let mut n = sh.db.get::<NotifyRec>(id)?.ok_or_else(ApiErr::not_found)?;
    let r = notify::deliver(&sh, &n, "test", "A test message from your NOCTURNE server.").await;
    n.last_sent = now();
    n.last_error = r.clone().err();
    sh.db.put(&mut n)?;
    match r {
        Ok(()) => ok(),
        Err(e) => Err(ApiErr(axum::http::StatusCode::BAD_GATEWAY, e)),
    }
}

// ---------------------------------------------------------------- server information

async fn tool(name: &str) -> Value {
    let out = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::process::Command::new(name)
            .arg("-version")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            let first = String::from_utf8_lossy(&o.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            json!({"available": true, "version": first})
        }
        _ => json!({"available": false, "version": null}),
    }
}

async fn info(State(sh): State<Shared>) -> ApiResult<Value> {
    let (ffmpeg, ffprobe) = tokio::join!(tool("ffmpeg"), tool("ffprobe"));
    let users = sh.db.all::<UserRec>()?;
    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_secs": now().saturating_sub(sh.started),
        "started": sh.started,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "paths": {
            "config": sh.paths.config,
            "data": sh.paths.data,
            "database": sh.paths.db(),
            "runtime": sh.paths.runtime,
            "gateway_data": crate::modules::gateway::data_dir(&sh),
        },
        "ffmpeg": ffmpeg,
        "ffprobe": ffprobe,
        "disk": crate::api::disks(&crate::api::disk_paths(&sh)),
        "users": users.len(),
        "users_disabled": users.iter().filter(|u| u.disabled).count(),
        "modules": sh.modules().status(&sh),
    })))
}

// ---------------------------------------------------------------- event watcher

/// Turn server events into activity entries, notifications and task results. Runs for the server's life.
pub fn watch(sh: Shared) {
    tokio::spawn(async move {
        let mut rx = sh.subscribe();
        loop {
            let e = tokio::select! {
                () = sh.stopped() => return,
                e = rx.recv() => e,
            };
            let e = match e {
                Ok(e) => e,
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            };
            match e {
                Event::History(h) => {
                    let title = sh
                        .db
                        .get::<Title>(h.title)
                        .ok()
                        .flatten()
                        .map_or_else(|| h.release.clone(), |t| t.name);
                    let (text, note) = match h.event {
                        HistoryEvent::Grabbed => (format!("grabbed {}", h.release), None),
                        HistoryEvent::Imported | HistoryEvent::Upgraded => (
                            format!("imported {title}"),
                            Some(("download_finished", format!("Downloaded: {title}"))),
                        ),
                        HistoryEvent::ImportFailed | HistoryEvent::DownloadFailed => (
                            format!("failed: {title}: {}", h.message),
                            Some((
                                "failure",
                                format!("Download failed: {title}: {}", h.message),
                            )),
                        ),
                        HistoryEvent::Removed => {
                            (format!("removed {} from the queue", h.release), None)
                        }
                    };
                    activity::log(&sh, "download", "", text, "");
                    if let Some((ev, t)) = note {
                        notify::send(&sh, ev, &t);
                    }
                }
                Event::Health(m) => {
                    if let Some(err) = m.error.filter(|e| !e.is_empty()) {
                        notify::send(&sh, "failure", &format!("Module {}: {err}", m.name));
                    }
                }
                Event::Job(j) if !j.running => {
                    note_task(
                        &sh,
                        &job_id(j.job),
                        j.message.unwrap_or_else(|| "done".into()),
                    );
                }
                _ => {}
            }
        }
    });
}
