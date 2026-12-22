//! Users, roles and permissions over real sockets: every route checks the permission it declares (a table of every built-in role against every route), callers see and change only their own sessions, keys, devices, requests and password, the guard rails around owners and administrators hold, and invites, activity, tasks, notifications, backup and restore work.
use nocturne_core::server::ServerConfig;
use nocturne_server::module::Registry;
use nocturne_server::perm::{Need, Perms};
use nocturne_server::state::{Paths, Secrets, Shared};
use serde_json::{Value, json};

struct Server {
    sh: Shared,
    base: String,
    owner: String,
    _dir: tempfile::TempDir,
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

async fn start_with(modules: Registry) -> Server {
    let d = tempfile::tempdir().unwrap();
    let mut cfg = ServerConfig::default();
    cfg.http.port = free_port();
    let sh = Shared::new(Paths::under(d.path()), cfg, Secrets::memory(), modules).unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nocturne_server::http::run(sh.clone(), Some(tx)));
    let addr = rx.await.unwrap()[0];
    let base = format!("http://{addr}/api/v1");
    let code = nocturne_server::auth::setup_code(&sh.paths);
    let (c, v) = call(
        "POST",
        &format!("{base}/setup"),
        None,
        Some(json!({"username": "owner", "password": "owner-pass", "code": code})),
    )
    .await;
    assert_eq!(c, 200, "{v}");
    Server {
        sh,
        owner: v["token"].as_str().unwrap().into(),
        base,
        _dir: d,
    }
}

async fn start() -> Server {
    start_with(Registry::new(vec![])).await
}

async fn call(method: &str, url: &str, token: Option<&str>, body: Option<Value>) -> (u16, Value) {
    let mut rb = reqwest::Client::new().request(method.parse().unwrap(), url);
    if let Some(t) = token {
        rb = rb.bearer_auth(t);
    }
    if let Some(b) = body {
        rb = rb.json(&b);
    }
    let r = rb.send().await.unwrap();
    let code = r.status().as_u16();
    (code, r.json().await.unwrap_or(Value::Null))
}

impl Server {
    async fn as_(&self, tok: &str, m: &str, p: &str, b: Option<Value>) -> (u16, Value) {
        call(m, &format!("{}{p}", self.base), Some(tok), b).await
    }
    /// A user with these roles; returns (id, session token).
    async fn user(&self, name: &str, roles: &[&str]) -> (u64, String) {
        let (c, v) = self
            .as_(
                &self.owner,
                "POST",
                "/users",
                Some(json!({"name": name, "password": format!("{name}-pass"), "roles": roles})),
            )
            .await;
        assert_eq!(c, 200, "{v}");
        (v["id"].as_u64().unwrap(), self.login(name).await)
    }
    async fn login(&self, name: &str) -> String {
        let (c, v) = call(
            "POST",
            &format!("{}/auth/login", self.base),
            None,
            Some(json!({"username": name, "password": format!("{name}-pass")})),
        )
        .await;
        assert_eq!(c, 200, "{name}: {v}");
        v["token"].as_str().unwrap().into()
    }
}

/// Every route answers 403 to a role without its permission and something else to a role with it; routes for any signed-in user never 403 on permission grounds; nothing but the public routes works without a credential.
#[tokio::test(flavor = "multi_thread")]
async fn every_route_checks_its_permission_for_every_built_in_role() {
    let s = start().await;
    let (_, routes) = nocturne_server::api::build(&s.sh);
    let mut people = vec![];
    for (key, _, _, perms) in nocturne_server::perm::builtin() {
        let (_, tok) = s.user(&format!("r-{key}"), &[key]).await;
        people.push((key, perms, tok));
    }
    let mut checked = 0;
    for (method, path, need) in &routes {
        let method = &method.to_ascii_uppercase();
        let p = path
            .split('/')
            .map(|s| if s.starts_with('{') { "999999" } else { s })
            .collect::<Vec<_>>()
            .join("/");
        let url = format!("{}{}", s.base.trim_end_matches("/api/v1"), p);
        let (anon, _) = call(method, &url, None, None).await;
        if *need != Need::Public {
            assert_eq!(anon, 401, "{method} {path} without a credential");
        }
        let Need::Perm(perm) = *need else { continue };
        for (key, perms, tok) in &people {
            let (code, v) = call(method, &url, Some(tok), None).await;
            if perms.has(perm) {
                assert_ne!(
                    code,
                    403,
                    "{key} has {} for {method} {path}: {v}",
                    perm.id()
                );
            } else {
                assert_eq!(code, 403, "{key} lacks {} for {method} {path}", perm.id());
            }
            checked += 1;
        }
    }
    assert!(checked > 100, "{checked}");
    s.sh.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_sees_and_changes_only_their_own_things() {
    let s = start().await;
    let (_, m) = s.user("mia", &["member"]).await;
    let (_, n) = s.user("noah", &["member"]).await;
    // API keys and sessions: each sees their own only.
    let (c, k) = s
        .as_(&n, "POST", "/apikeys", Some(json!({"name": "noah key"})))
        .await;
    assert_eq!(c, 200);
    let nk = k["id"].as_str().unwrap().to_string();
    let (_, keys) = s.as_(&m, "GET", "/apikeys", None).await;
    assert_eq!(keys, json!([]));
    assert_eq!(
        s.as_(&m, "DELETE", &format!("/apikeys/{nk}"), None).await.0,
        404
    );
    let (_, sess) = s.as_(&m, "GET", "/auth/sessions", None).await;
    assert_eq!(sess.as_array().unwrap().len(), 1);
    let (_, devs) = s.as_(&m, "GET", "/devices", None).await;
    assert!(
        devs.as_array()
            .unwrap()
            .iter()
            .all(|d| d["user_name"] == "mia"),
        "{devs}"
    );
    let (_, all) = s.as_(&s.owner, "GET", "/devices", None).await;
    let noah_dev = all
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["user_name"] == "noah")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        s.as_(&m, "DELETE", &format!("/devices/{noah_dev}"), None)
            .await
            .0,
        404
    );
    // Admin routes: no.
    for (meth, p) in [
        ("GET", "/users"),
        ("GET", "/config"),
        ("GET", "/logs"),
        ("GET", "/backup"),
        ("GET", "/roles"),
        ("GET", "/info"),
        ("GET", "/tasks"),
    ] {
        assert_eq!(s.as_(&m, meth, p, None).await.0, 403, "{p}");
    }
    // Their own password: noah's sessions survive mia's change.
    let (c, _) = s
        .as_(
            &m,
            "PUT",
            "/auth/password",
            Some(json!({"current": "mia-pass", "new": "mia-pass-2"})),
        )
        .await;
    assert_eq!(c, 200);
    assert_eq!(s.as_(&n, "GET", "/auth/me", None).await.0, 200);
    // Activity: only their own entries.
    let (_, act) = s.as_(&n, "GET", "/activity", None).await;
    assert!(!act.as_array().unwrap().is_empty());
    assert!(
        act.as_array().unwrap().iter().all(|a| a["actor"] == "noah"),
        "{act}"
    );
    let (_, me) = s.as_(&m, "GET", "/auth/me", None).await;
    assert_eq!(
        (me["admin"].as_bool(), me["roles"].clone()),
        (Some(false), json!(["member"]))
    );
    s.sh.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn guard_rails_around_owners_and_administrators() {
    let s = start().await;
    let (aid, a) = s.user("ada", &["admin"]).await;
    let (lid, l) = s.user("lee", &["library_manager"]).await;
    let owner_id = s.as_(&s.owner, "GET", "/auth/me", None).await.1["id"]
        .as_u64()
        .unwrap();
    // An admin cannot touch an owner, nor make one.
    assert_eq!(
        s.as_(&a, "DELETE", &format!("/users/{owner_id}"), None)
            .await
            .0,
        403
    );
    assert_eq!(
        s.as_(
            &a,
            "PUT",
            &format!("/users/{owner_id}"),
            Some(json!({"disabled": true}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        s.as_(
            &a,
            "PUT",
            &format!("/users/{lid}"),
            Some(json!({"roles": ["owner"]}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        s.as_(
            &a,
            "POST",
            "/users",
            Some(json!({"name": "x", "password": "xxxxxxxx", "roles": ["owner"]}))
        )
        .await
        .0,
        403
    );
    // But manages others, within what it has.
    assert_eq!(
        s.as_(
            &a,
            "PUT",
            &format!("/users/{lid}"),
            Some(json!({"max_age": 12}))
        )
        .await
        .0,
        200
    );
    // A library manager manages no users.
    assert_eq!(
        s.as_(
            &l,
            "POST",
            "/users",
            Some(json!({"name": "y", "password": "yyyyyyyy"}))
        )
        .await
        .0,
        403
    );
    // Nobody removes their own users.manage, disables or deletes themselves.
    assert_eq!(
        s.as_(
            &a,
            "PUT",
            &format!("/users/{aid}"),
            Some(json!({"roles": ["member"]}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        s.as_(
            &a,
            "PUT",
            &format!("/users/{aid}"),
            Some(json!({"disabled": true}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        s.as_(&a, "DELETE", &format!("/users/{aid}"), None).await.0,
        403
    );
    // The last owner stays.
    assert_eq!(
        s.as_(
            &s.owner,
            "PUT",
            &format!("/users/{owner_id}"),
            Some(json!({"roles": ["admin"]}))
        )
        .await
        .0,
        403
    );
    // A second owner makes it possible; the first may then step down.
    assert_eq!(
        s.as_(
            &s.owner,
            "PUT",
            &format!("/users/{aid}"),
            Some(json!({"roles": ["owner"]}))
        )
        .await
        .0,
        200
    );
    assert_eq!(
        s.as_(
            &s.owner,
            "PUT",
            &format!("/users/{owner_id}"),
            Some(json!({"roles": ["admin"]}))
        )
        .await
        .0,
        200
    );
    // Now ada is the last owner.
    assert_eq!(
        s.as_(
            &a,
            "PUT",
            &format!("/users/{aid}"),
            Some(json!({"roles": ["admin"]}))
        )
        .await
        .0,
        403
    );
    // Disabling ends sessions and sign-in.
    assert_eq!(
        s.as_(
            &a,
            "PUT",
            &format!("/users/{lid}"),
            Some(json!({"disabled": true}))
        )
        .await
        .0,
        200
    );
    assert_eq!(s.as_(&l, "GET", "/auth/me", None).await.0, 401);
    let (c, _) = call(
        "POST",
        &format!("{}/auth/login", s.base),
        None,
        Some(json!({"username": "lee", "password": "lee-pass"})),
    )
    .await;
    assert_eq!(c, 401);
    // Every change is in the activity log with who did it.
    let (_, act) = s.as_(&a, "GET", "/activity?kind=user", None).await;
    assert!(
        act.as_array()
            .unwrap()
            .iter()
            .any(|e| e["actor"] == "ada" && e["text"].as_str().unwrap().contains("disabled")),
        "{act}"
    );
    s.sh.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn roles_are_created_edited_guarded_and_deleted() {
    let s = start().await;
    let (_, perms) = s.as_(&s.owner, "GET", "/permissions", None).await;
    assert!(
        perms["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == "server.network" && p["risky"] == true)
    );
    let (c, r) = s
        .as_(
            &s.owner,
            "POST",
            "/roles",
            Some(json!({"name": "Requesters", "permissions": ["requests.create", "media.play"]})),
        )
        .await;
    assert_eq!(c, 200, "{r}");
    let key = r["key"].as_str().unwrap().to_string();
    assert_eq!(
        s.as_(
            &s.owner,
            "POST",
            "/roles",
            Some(json!({"name": "requesters", "permissions": []}))
        )
        .await
        .0,
        409
    );
    assert_eq!(
        s.as_(
            &s.owner,
            "POST",
            "/roles",
            Some(json!({"name": "Bad", "permissions": ["no.such"]}))
        )
        .await
        .0,
        400
    );
    let (_, tok) = s.user("rae", &[&key]).await;
    assert_eq!(s.as_(&tok, "GET", "/users", None).await.0, 403);
    assert_eq!(
        s.as_(&s.owner, "DELETE", &format!("/roles/{key}"), None)
            .await
            .0,
        409,
        "in use"
    );
    assert_eq!(
        s.as_(
            &s.owner,
            "PUT",
            "/roles/owner",
            Some(json!({"name": "Owner", "permissions": []}))
        )
        .await
        .0,
        403
    );
    assert_eq!(
        s.as_(&s.owner, "DELETE", "/roles/member", None).await.0,
        403
    );
    // Editing a role changes what its members may do at once.
    let (c, _) = s
        .as_(&s.owner, "PUT", &format!("/roles/{key}"), Some(json!({"name": "Requesters", "permissions": ["requests.create", "media.play", "users.manage"]})))
        .await;
    assert_eq!(c, 200);
    assert_eq!(s.as_(&tok, "GET", "/users", None).await.0, 200);
    let (_, roles) = s.as_(&s.owner, "GET", "/roles", None).await;
    let r = roles
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == key)
        .unwrap();
    assert_eq!(r["members"], 1);
    assert_eq!(roles[0]["key"], "owner");
    assert_eq!(roles[0]["editable"], false);
    s.sh.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn invites_let_someone_choose_their_own_password_once() {
    let s = start().await;
    let (c, inv) = s
        .as_(
            &s.owner,
            "POST",
            "/invites",
            Some(json!({"roles": ["restricted"], "max_age": 10, "hours": 2})),
        )
        .await;
    assert_eq!(c, 200, "{inv}");
    let token = inv["token"].as_str().unwrap().to_string();
    let (c, shown) = call("GET", &format!("{}/invite/{token}", s.base), None, None).await;
    assert_eq!(
        (c, shown["roles"].clone()),
        (200, json!(["Restricted / Kids"]))
    );
    let (c, v) = call(
        "POST",
        &format!("{}/invite/{token}", s.base),
        None,
        Some(json!({"username": "kid", "password": "kid-pass"})),
    )
    .await;
    assert_eq!(c, 200, "{v}");
    assert_eq!(v["user"]["roles"], json!(["restricted"]));
    let (_, users) = s.as_(&s.owner, "GET", "/users", None).await;
    let kid = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == "kid")
        .unwrap();
    assert_eq!(kid["max_age"], 10);
    // "Allow unrated items": off by default for Restricted / Kids, settable, and `null` returns to the default.
    assert_eq!(kid["allow_unrated"], false);
    let kid_id = kid["id"].as_u64().unwrap();
    let unrated = async |body: Value| {
        let (c, v) = s
            .as_(&s.owner, "PUT", &format!("/users/{kid_id}"), Some(body))
            .await;
        assert_eq!(c, 200, "{v}");
        let (_, u) = s
            .as_(&s.owner, "GET", &format!("/users/{kid_id}"), None)
            .await;
        u["allow_unrated"].clone()
    };
    assert_eq!(unrated(json!({"allow_unrated": true})).await, true);
    assert_eq!(unrated(json!({"allow_unrated": null})).await, false);
    // Blocked and allowed tags: stored trimmed, lower case, without duplicates; absent leaves the list alone.
    let (c, v) = s
        .as_(
            &s.owner,
            "PUT",
            &format!("/users/{kid_id}"),
            Some(json!({"blocked_tags": [" Gore ", "gore", "", "Horror"], "allowed_tags": ["Family"]})),
        )
        .await;
    assert_eq!(c, 200, "{v}");
    let (_, u) = s
        .as_(&s.owner, "GET", &format!("/users/{kid_id}"), None)
        .await;
    assert_eq!(
        (u["blocked_tags"].clone(), u["allowed_tags"].clone()),
        (json!(["gore", "horror"]), json!(["family"]))
    );
    assert_eq!(unrated(json!({"max_age": 10})).await, false);
    let (_, u) = s
        .as_(&s.owner, "GET", &format!("/users/{kid_id}"), None)
        .await;
    assert_eq!(u["blocked_tags"], json!(["gore", "horror"]));
    let (_, users) = s.as_(&s.owner, "GET", "/users", None).await;
    assert!(
        users
            .as_array()
            .unwrap()
            .iter()
            .filter(|u| u["name"] != "kid")
            .all(|u| u["allow_unrated"] == true),
        "{users}"
    );
    assert_eq!(
        call("GET", &format!("{}/invite/{token}", s.base), None, None)
            .await
            .0,
        404,
        "used up"
    );
    assert_eq!(
        call(
            "GET",
            &format!("{}/invite/{}", s.base, "0".repeat(64)),
            None,
            None
        )
        .await
        .0,
        404
    );
    s.sh.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn activity_tasks_info_and_notifications() {
    let s = start().await;
    let _ = call(
        "POST",
        &format!("{}/auth/login", s.base),
        None,
        Some(json!({"username": "owner", "password": "wrong-one"})),
    )
    .await;
    let (_, act) = s
        .as_(&s.owner, "GET", "/activity?kind=signin_failed", None)
        .await;
    assert_eq!(act[0]["actor"], "owner");
    let (_, tasks) = s.as_(&s.owner, "GET", "/tasks", None).await;
    assert!(
        tasks
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == "rss_sync" && t["available"] == false)
    );
    let (c, r) = s
        .as_(&s.owner, "POST", "/tasks/prune_activity/run", None)
        .await;
    assert_eq!(c, 200, "{r}");
    let (_, tasks) = s.as_(&s.owner, "GET", "/tasks", None).await;
    assert!(
        tasks
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == "prune_activity" && t["last_result"].is_string())
    );
    let (c, info) = s.as_(&s.owner, "GET", "/info", None).await;
    assert_eq!(c, 200);
    assert!(
        info["paths"]["data"].is_string()
            && info["ffmpeg"]["available"].is_boolean()
            && info["disk"].is_array()
    );

    // A webhook target on a local listener: the address goes to the keyring, never back out.
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/hook?secret=abc", l.local_addr().unwrap());
    let got = tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut c, _) = l.accept().await.unwrap();
        let mut buf = vec![0u8; 4096];
        let n = c.read(&mut buf).await.unwrap();
        c.write_all(b"HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n")
            .await
            .unwrap();
        String::from_utf8_lossy(&buf[..n]).to_string()
    });
    let (c, v) = s
        .as_(&s.owner, "POST", "/notifications", Some(json!({"name": "hook", "kind": "webhook", "events": ["download_finished"], "url": url})))
        .await;
    assert_eq!(c, 200, "{v}");
    let id = v["id"].as_u64().unwrap();
    let (_, list) = s.as_(&s.owner, "GET", "/notifications", None).await;
    assert_eq!(list["targets"][0]["url_set"], true);
    assert!(!list.to_string().contains("secret=abc"));
    assert_eq!(
        s.sh.secrets.get(&format!("notify:{id}")).as_deref(),
        Some(url.as_str())
    );
    assert_eq!(
        s.as_(&s.owner, "POST", &format!("/notifications/{id}/test"), None)
            .await
            .0,
        200
    );
    assert!(got.await.unwrap().contains("\"event\":\"test\""));
    assert_eq!(
        s.as_(
            &s.owner,
            "POST",
            "/notifications",
            Some(json!({"name": "x", "kind": "ntfy", "url": "file:///etc/passwd"}))
        )
        .await
        .0,
        400
    );
    assert_eq!(
        s.as_(&s.owner, "DELETE", &format!("/notifications/{id}"), None)
            .await
            .0,
        200
    );
    assert!(s.sh.secrets.get(&format!("notify:{id}")).is_none());
    s.sh.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_restores_on_a_fresh_server_without_secrets() {
    let a = start().await;
    let (_, _) = a.user("sam", &["member"]).await;
    // As after the gateway's first start: its account was looked at (and moved, if it was a 0.7 one).
    let done = nocturne_server::modules::gateway::LEGACY_DONE;
    a.sh.db.set_meta(done, 1).unwrap();
    let (_, k) = a
        .as_(&a.owner, "POST", "/apikeys", Some(json!({"name": "k"})))
        .await;
    let key = k["key"].as_str().unwrap().to_string();
    let r = reqwest::Client::new()
        .get(format!("{}/backup", a.base))
        .bearer_auth(&a.owner)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert!(
        r.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .contains("nocturne-backup")
    );
    let text = r.text().await.unwrap();
    assert!(
        !text.contains(&key) && !text.contains(&a.owner),
        "no tokens"
    );
    assert!(!text.contains("\"tokens\""), "no token table");
    let doc: Value = serde_json::from_str(&text).unwrap();

    // A fresh server: restore instead of setup, with the setup code.
    let d = tempfile::tempdir().unwrap();
    let mut cfg = ServerConfig::default();
    cfg.http.port = free_port();
    let sh = Shared::new(
        Paths::under(d.path()),
        cfg,
        Secrets::memory(),
        Registry::new(vec![]),
    )
    .unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nocturne_server::http::run(sh.clone(), Some(tx)));
    let base = format!("http://{}/api/v1", rx.await.unwrap()[0]);
    assert_eq!(
        call(
            "POST",
            &format!("{base}/setup/restore"),
            None,
            Some(doc.clone())
        )
        .await
        .0,
        403,
        "no code"
    );
    let code = nocturne_server::auth::setup_code(&sh.paths).unwrap();
    let (c, v) = call(
        "POST",
        &format!("{base}/setup/restore?code={code}"),
        None,
        Some(doc.clone()),
    )
    .await;
    assert_eq!(c, 200, "{v}");
    let (c, _) = call(
        "POST",
        &format!("{base}/auth/login"),
        None,
        Some(json!({"username": "sam", "password": "sam-pass"})),
    )
    .await;
    assert_eq!(c, 200, "the user signs in with the old password");
    assert!(
        sh.db.meta(done).unwrap().is_some(),
        "the restored gateway account is not moved again"
    );
    assert_eq!(
        call(
            "POST",
            &format!("{base}/setup/restore?code={code}"),
            None,
            Some(doc)
        )
        .await
        .0,
        409,
        "only once"
    );
    // New users get ids after the restored ones.
    let (_, t) = call(
        "POST",
        &format!("{base}/auth/login"),
        None,
        Some(json!({"username": "owner", "password": "owner-pass"})),
    )
    .await;
    let t = t["token"].as_str().unwrap();
    let (c, v) = call(
        "POST",
        &format!("{base}/users"),
        Some(t),
        Some(json!({"name": "new", "password": "new-pass1"})),
    )
    .await;
    assert_eq!(c, 200);
    assert!(v["id"].as_u64().unwrap() > 2);
    a.sh.stop();
    sh.stop();
}

#[test]
fn the_permission_sets_of_built_in_roles_are_distinct_steps() {
    let r = |k: &str| {
        nocturne_server::perm::builtin()
            .into_iter()
            .find(|b| b.0 == k)
            .unwrap()
            .3
    };
    assert!(r("owner").contains(r("admin")) && r("admin").contains(r("library_manager")));
    assert!(r("member").contains(r("restricted")) && r("restricted").contains(r("guest")));
    assert_ne!(r("guest"), Perms::NONE);
}
