//! What a gateway client keeps for the signed-in account: display preferences (`/DisplayPreferences/{id}`: view type, sort, home section order, custom prefs) and the user configuration (`UserConfiguration`: language and subtitle defaults, next-episode auto play, ...). Never sent to a server.
//!
//! One file, `userprefs.json` (0600, atomic), keyed by the account the request is signed in as. The user id in a path or query is ignored: nobody writes another account's record. Entries are capped (64 KB each, 200 display preference entries per account). The files of 0.8.2 and before (`displayprefs.json`, `userconfig.json`, one record for everybody) belong to the `users.toml` account and are read once, the way `userdata.json` version 1 is.
use crate::server::{Access, Routes};
use crate::state::State;
use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State as St};
use axum::http::StatusCode;
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;

pub const MAX_ENTRY_BYTES: usize = 64 * 1024;
pub const MAX_ENTRIES: usize = 200;

#[derive(Serialize, Deserialize, Default, Clone)]
struct Acct {
    /// `<id>|<client>` (lower case) to what the client saved.
    #[serde(default)]
    prefs: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    config: Option<Value>,
}

#[derive(Serialize, Deserialize, Default)]
struct File {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    accounts: BTreeMap<String, Acct>,
}

fn key(id: &str, client: Option<&str>) -> String {
    format!(
        "{}|{}",
        id.to_ascii_lowercase(),
        client.unwrap_or("").to_ascii_lowercase()
    )
}

impl File {
    /// `userprefs.json`, else the 0.8.2 files as the record of `legacy` (the `users.toml` account).
    fn load(dir: &std::path::Path, legacy: &str) -> Self {
        if let Some(f) = std::fs::read(dir.join("userprefs.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<File>(&b).ok())
        {
            return f;
        }
        let mut a = Acct::default();
        if let Some(m) = std::fs::read(dir.join("displayprefs.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<BTreeMap<String, Value>>(&b).ok())
        {
            a.prefs = m;
        }
        a.config = std::fs::read(dir.join("userconfig.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .filter(Value::is_object);
        let mut f = File {
            version: 1,
            ..Default::default()
        };
        if !a.prefs.is_empty() || a.config.is_some() {
            f.accounts.insert(legacy.to_string(), a);
        }
        f
    }

    fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    fn put_pref(&mut self, acct: &str, k: String, v: Value) -> Result<(), StatusCode> {
        let a = self.accounts.entry(acct.to_string()).or_default();
        if a.prefs.len() >= MAX_ENTRIES && !a.prefs.contains_key(&k) {
            return Err(StatusCode::INSUFFICIENT_STORAGE);
        }
        a.prefs.insert(k, v);
        Ok(())
    }
}

/// The records of every account, loaded on first use. One shared instance (`state.ext::<Prefs>()`).
#[derive(Default)]
pub struct Prefs(Mutex<Option<File>>);

impl Prefs {
    fn read<R>(&self, st: &State, f: impl FnOnce(&File) -> R) -> R {
        let mut g = self.0.lock().unwrap();
        f(g.get_or_insert_with(|| File::load(&st.paths.data, &st.users.user_id())))
    }

    /// Change the records; the new file content comes back for [`save`].
    fn write<R>(&self, st: &State, f: impl FnOnce(&mut File) -> R) -> (R, Vec<u8>) {
        let mut g = self.0.lock().unwrap();
        let file = g.get_or_insert_with(|| File::load(&st.paths.data, &st.users.user_id()));
        let r = f(file);
        (r, file.bytes())
    }
}

async fn save(st: &State, bytes: Vec<u8>) {
    let path = st.paths.data.join("userprefs.json");
    let _ = tokio::task::spawn_blocking(move || crate::config::write_private(&path, &bytes)).await;
}

/// What `account` last saved as its user configuration, if anything (merged over the defaults of `UserDto.Configuration`).
pub fn user_config(st: &State, account: &str) -> Option<Value> {
    st.ext::<Prefs>()
        .read(st, |f| f.accounts.get(account)?.config.clone())
}

fn me(st: &State) -> String {
    crate::auth::me_account(st).id
}

#[derive(Deserialize)]
struct PrefQuery {
    client: Option<String>,
}

fn default_prefs(id: &str, client: &Option<String>) -> Value {
    json!({
        "Id": id, "SortBy": "SortName", "RememberIndexing": false, "PrimaryImageHeight": 250,
        "PrimaryImageWidth": 250, "CustomPrefs": {}, "ScrollDirection": "Horizontal", "ShowBackdrop": true,
        "RememberSorting": false, "SortOrder": "Ascending", "ShowSidebar": false,
        "Client": client.clone().unwrap_or_default(),
    })
}

async fn get_prefs(
    St(st): St<State>,
    Path(id): Path<String>,
    Query(q): Query<PrefQuery>,
) -> Json<Value> {
    let k = key(&id, q.client.as_deref());
    let acct = me(&st);
    let v = st
        .ext::<Prefs>()
        .read(&st, |f| f.accounts.get(&acct)?.prefs.get(&k).cloned());
    Json(v.unwrap_or_else(|| default_prefs(&id, &q.client)))
}

async fn set_prefs(
    St(st): St<State>,
    Path(id): Path<String>,
    Query(q): Query<PrefQuery>,
    body: Bytes,
) -> StatusCode {
    if body.len() > MAX_ENTRY_BYTES {
        return StatusCode::PAYLOAD_TOO_LARGE;
    }
    let Some(mut v) = serde_json::from_slice::<Value>(&body)
        .ok()
        .filter(Value::is_object)
    else {
        return StatusCode::BAD_REQUEST;
    };
    v["Id"] = json!(id);
    let (k, acct) = (key(&id, q.client.as_deref()), me(&st));
    let (r, bytes) = st.ext::<Prefs>().write(&st, |f| f.put_pref(&acct, k, v));
    match r {
        Ok(()) => {
            save(&st, bytes).await;
            StatusCode::NO_CONTENT
        }
        Err(c) => c,
    }
}

/// `POST /Users/Configuration` (and the older `/Users/{userId}/Configuration`): the whole configuration object, as the client sends it.
async fn set_user_config(St(st): St<State>, body: Bytes) -> StatusCode {
    if body.len() > MAX_ENTRY_BYTES {
        return StatusCode::PAYLOAD_TOO_LARGE;
    }
    let Some(v) = serde_json::from_slice::<Value>(&body)
        .ok()
        .filter(Value::is_object)
    else {
        return StatusCode::BAD_REQUEST;
    };
    let acct = me(&st);
    let ((), bytes) = st.ext::<Prefs>().write(&st, |f| {
        f.accounts.entry(acct).or_default().config = Some(v);
    });
    save(&st, bytes).await;
    StatusCode::NO_CONTENT
}

pub fn routes(r: Routes) -> Routes {
    r.add(
        "/DisplayPreferences/{displayPreferencesId}",
        Access::Auth,
        get(get_prefs).post(set_prefs),
    )
    .add("/Users/Configuration", Access::Auth, post(set_user_config))
    .add(
        "/Users/{userId}/Configuration",
        Access::Auth,
        post(set_user_config),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_per_account_capped_and_survive_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let mut f = File::load(d.path(), "legacy");
        f.put_pref(
            "a",
            key("usersettings", Some("Emby")),
            json!({"SortBy": "X"}),
        )
        .unwrap();
        f.accounts.entry("b".into()).or_default().config = Some(json!({"SubtitleMode": "Always"}));
        std::fs::write(d.path().join("userprefs.json"), f.bytes()).unwrap();
        let g = File::load(d.path(), "legacy");
        assert_eq!(g.accounts["a"].prefs["usersettings|emby"]["SortBy"], "X");
        assert!(g.accounts["b"].prefs.is_empty() && !g.accounts.contains_key("legacy"));
        assert_eq!(
            g.accounts["b"].config.as_ref().unwrap()["SubtitleMode"],
            "Always"
        );
        let mut f = g;
        for i in 0..MAX_ENTRIES - 1 {
            f.put_pref("a", format!("id{i}|"), json!({})).unwrap();
        }
        assert_eq!(
            f.put_pref("a", "one-more|".into(), json!({})),
            Err(StatusCode::INSUFFICIENT_STORAGE)
        );
        // Overwriting an entry that exists is still fine, and another account has its own budget.
        f.put_pref("a", "id1|".into(), json!({"x": 1})).unwrap();
        f.put_pref("b", "one-more|".into(), json!({})).unwrap();
    }

    #[test]
    fn the_files_of_before_belong_to_the_legacy_account() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("displayprefs.json"),
            br#"{"usersettings|emby":{"SortBy":"Old"}}"#,
        )
        .unwrap();
        std::fs::write(
            d.path().join("userconfig.json"),
            br#"{"SubtitleMode":"None"}"#,
        )
        .unwrap();
        let f = File::load(d.path(), "legacy");
        assert_eq!(
            f.accounts["legacy"].prefs["usersettings|emby"]["SortBy"],
            "Old"
        );
        assert_eq!(
            f.accounts["legacy"].config.as_ref().unwrap()["SubtitleMode"],
            "None"
        );
        assert!(!f.accounts.contains_key("other"));
    }
}
