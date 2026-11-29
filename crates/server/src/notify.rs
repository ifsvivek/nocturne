//! Notifications: optional targets (a JSON webhook, an ntfy topic URL or a Discord webhook) told about approved requests, finished downloads and failures. A target's URL often is its secret, so it lives in the keyring (`server:notify:<id>`); the store keeps only name, kind and events.
use crate::rec;
use crate::state::{Shared, now};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;

/// Events a target can ask for.
pub const EVENTS: [(&str, &str); 4] = [
    ("request_approved", "A request was approved"),
    (
        "download_finished",
        "A download was imported into the library",
    ),
    (
        "failure",
        "A download or import failed, or a module stopped with an error",
    ),
    ("test", "A test message from the dashboard"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Webhook,
    Ntfy,
    Discord,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NotifyRec {
    pub id: u64,
    pub name: String,
    pub kind: Kind,
    pub events: Vec<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub last_sent: u64,
    #[serde(default)]
    pub last_error: Option<String>,
}

fn yes() -> bool {
    true
}

rec!(NotifyRec, "notifications");

pub fn secret_name(id: u64) -> String {
    format!("notify:{id}")
}

/// Only http(s) URLs, no credentials in the URL's user part shown anywhere (the whole URL stays in the keyring).
pub fn check_url(u: &str) -> Result<(), String> {
    match reqwest::Url::parse(u.trim()) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => Ok(()),
        _ => Err("give an http:// or https:// address".into()),
    }
}

/// Tell every enabled target that asked for `event`. Sends in the background; the result is kept on the target.
pub fn send(sh: &Shared, event: &str, text: &str) {
    let Ok(all) = sh.db.all::<NotifyRec>() else {
        return;
    };
    for t in all
        .into_iter()
        .filter(|t| t.enabled && (event == "test" || t.events.iter().any(|e| e == event)))
    {
        let (sh, event, text) = (sh.clone(), event.to_string(), text.to_string());
        tokio::spawn(async move {
            let r = deliver(&sh, &t, &event, &text).await;
            if let Ok(Some(mut cur)) = sh.db.get::<NotifyRec>(t.id) {
                cur.last_sent = now();
                cur.last_error = r.err();
                let _ = sh.db.put(&mut cur);
            }
        });
    }
}

pub async fn deliver(sh: &Shared, t: &NotifyRec, event: &str, text: &str) -> Result<(), String> {
    let url = sh
        .secrets
        .get(&secret_name(t.id))
        .ok_or("the address is missing from the keyring")?;
    let c = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("NOCTURNE server")
        .build()
        .map_err(|e| e.to_string())?;
    let rb = match t.kind {
        Kind::Webhook => c.post(&url).json(&json!({
            "event": event, "text": text, "at": now(), "server": "NOCTURNE",
        })),
        Kind::Ntfy => c
            .post(&url)
            .header("Title", "NOCTURNE")
            .header("Tags", event)
            .body(text.to_string()),
        Kind::Discord => c.post(&url).json(&json!({ "content": text })),
    };
    // The URL may hold a token: errors are reported without it.
    let r = rb.send().await.map_err(|e| {
        if e.is_timeout() {
            "timed out".to_string()
        } else {
            "could not reach the address".to_string()
        }
    })?;
    if r.status().is_success() {
        Ok(())
    } else {
        Err(format!("the address answered {}", r.status().as_u16()))
    }
}
