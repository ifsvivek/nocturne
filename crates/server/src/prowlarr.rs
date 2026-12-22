//! Prowlarr as a source of Torznab / Newznab feeds: detect it on the usual local addresses, connect with its API key (kept only in the keyring), list its indexers and import the ones the user picks. Nothing is imported on its own. GET only, no redirects, short timeouts, and only loopback, private or single-label hosts unless the user confirms a public one.
use crate::db::Res;
use crate::library::Engine;
use crate::state::Shared;
use nocturne_arr_types::{IndexerDef, MediaKind, Protocol};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::net::IpAddr;
use std::time::Duration;

const URL_KEY: &str = "prowlarr:url";
const API_KEY: &str = "prowlarr:key";
/// Where a local Prowlarr usually answers (`prowlarr` is the container name on a shared network).
pub const USUAL: [&str; 3] = [
    "http://127.0.0.1:9696",
    "http://localhost:9696",
    "http://prowlarr:9696",
];

fn http(secs: u64) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(secs))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("static client")
}

/// Trimmed `http(s)://host[:port][/base]` with no query, or why not. `allow_public` is the user's confirmation for a host that is neither local nor private.
pub fn check_addr(url: &str, allow_public: bool) -> Res<String> {
    let u = reqwest::Url::parse(url.trim())
        .map_err(|_| "enter an address like http://127.0.0.1:9696")?;
    if !matches!(u.scheme(), "http" | "https") || !u.username().is_empty() || u.password().is_some()
    {
        return Err("the address must be http:// or https:// without a user name".into());
    }
    let host = u
        .host_str()
        .ok_or("the address has no host")?
        .to_lowercase();
    let local = match host.trim_matches(['[', ']']).parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => a.is_loopback() || a.is_private() || a.is_link_local(),
        Ok(IpAddr::V6(a)) => {
            a.is_loopback()
                || (a.segments()[0] & 0xfe00) == 0xfc00
                || (a.segments()[0] & 0xffc0) == 0xfe80
        }
        // A name without a dot is a container or LAN host; the usual private suffixes too.
        Err(_) => {
            !host.contains('.')
                || [".local", ".lan", ".home.arpa", ".internal"]
                    .iter()
                    .any(|s| host.ends_with(s))
        }
    };
    if !local && !allow_public {
        return Err("that is a public address; only local and private addresses are accepted unless you confirm it".into());
    }
    Ok(u.as_str()
        .trim_end_matches('/')
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .to_string())
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Found {
    pub url: String,
    pub version: Option<String>,
}

/// Prowlarr's public `/ping` and `/initialize.json` (no key needed). The key in the latter is never read.
async fn probe(url: &str) -> Option<Found> {
    let c = http(2);
    let ping: Value = c
        .get(format!("{url}/ping"))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    if ping["status"] != "OK" {
        return None;
    }
    let init: Value = c
        .get(format!("{url}/initialize.json"))
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    let name = init["instanceName"].as_str().unwrap_or("Prowlarr");
    (name.to_lowercase().contains("prowlarr") && init["apiRoot"] == "/api/v1").then(|| Found {
        url: url.into(),
        version: init["version"].as_str().map(String::from),
    })
}

/// Probe `candidates` (already checked) at the same time.
pub async fn probe_all(candidates: Vec<String>) -> Vec<Found> {
    let hs: Vec<_> = candidates
        .into_iter()
        .map(|u| tokio::spawn(async move { probe(&u).await }))
        .collect();
    let mut out = Vec::new();
    for h in hs {
        if let Ok(Some(f)) = h.await {
            out.push(f);
        }
    }
    out
}

/// The fixed list plus the address the user set before.
pub async fn detect(sh: &Shared) -> Vec<Found> {
    let mut c: Vec<String> = USUAL.iter().map(|s| s.to_string()).collect();
    if let Some(u) = sh.secrets.get(URL_KEY).filter(|u| !c.contains(u)) {
        c.push(u);
    }
    probe_all(c).await
}

#[derive(Serialize, Default, Debug)]
pub struct Status {
    pub url: Option<String>,
    pub connected: bool,
    pub version: Option<String>,
    pub error: Option<String>,
}

async fn get_json(url: &str, path: &str, key: &str) -> Res<Value> {
    let r = http(8)
        .get(format!("{url}{path}"))
        .header("X-Api-Key", key)
        .send()
        .await
        .map_err(|_| "Prowlarr cannot be reached at that address".to_string())?;
    match r.status().as_u16() {
        200 => r
            .json()
            .await
            .map_err(|_| "that does not look like Prowlarr".to_string()),
        401 | 403 => Err("Prowlarr refused the API key".into()),
        s => Err(format!("Prowlarr answered {s}")),
    }
}

fn stored(sh: &Shared) -> Option<(String, String)> {
    Some((sh.secrets.get(URL_KEY)?, sh.secrets.get(API_KEY)?))
}

pub async fn status(sh: &Shared) -> Status {
    let Some((url, key)) = stored(sh) else {
        return Status::default();
    };
    match get_json(&url, "/api/v1/system/status", &key).await {
        Ok(v) => Status {
            url: Some(url),
            connected: true,
            version: v["version"].as_str().map(String::from),
            error: None,
        },
        Err(e) => Status {
            url: Some(url),
            error: Some(e),
            ..Default::default()
        },
    }
}

/// Validate against `system/status`, then keep the address and the key.
pub async fn connect(sh: &Shared, url: &str, key: &str, allow_public: bool) -> Res<Status> {
    let url = check_addr(url, allow_public)?;
    let key = key.trim();
    if key.is_empty() {
        return Err("enter Prowlarr's API key (Settings > General)".into());
    }
    get_json(&url, "/api/v1/system/status", key).await?;
    sh.secrets.set(URL_KEY, Some(&url))?;
    sh.secrets.set(API_KEY, Some(key))?;
    Ok(status(sh).await)
}

pub fn forget(sh: &Shared) -> Res<()> {
    sh.secrets.set(URL_KEY, None)?;
    sh.secrets.set(API_KEY, None)
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub name: String,
    pub protocol: Protocol,
    pub enabled: bool,
    pub kinds: Vec<MediaKind>,
    pub imported: bool,
    /// Still in Prowlarr; false only for an imported feed Prowlarr no longer has.
    pub present: bool,
}

/// Newznab top-level category (2000 movies, 3000 audio, 5000 TV, 7000 books) to a kind.
fn kinds_of(ix: &Value) -> Vec<MediaKind> {
    let mut k = Vec::new();
    let mut add = |id: u64| {
        let m = match id / 1000 {
            2 => MediaKind::Movie,
            3 => MediaKind::Music,
            5 => MediaKind::Series,
            7 => MediaKind::Book,
            _ => return,
        };
        if !k.contains(&m) {
            k.push(m);
        }
    };
    for c in ix["capabilities"]["categories"]
        .as_array()
        .into_iter()
        .flatten()
    {
        add(c["id"].as_u64().unwrap_or(0));
    }
    k
}

fn feed(url: &str, id: u64) -> String {
    format!("{url}/{id}/api")
}

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// Prowlarr's indexers, marked with what NOCTURNE already has; imported feeds Prowlarr dropped come last with `present: false`.
pub async fn list(sh: &Shared) -> Res<Vec<Entry>> {
    let (url, key) = stored(sh).ok_or("connect Prowlarr first")?;
    let v = get_json(&url, "/api/v1/indexer", &key).await?;
    let have: Vec<IndexerDef> = sh.db.all()?;
    let mut out: Vec<Entry> = Vec::new();
    for ix in v.as_array().ok_or("unexpected answer from Prowlarr")? {
        let Some(id) = ix["id"].as_u64() else {
            continue;
        };
        out.push(Entry {
            id,
            name: ix["name"].as_str().unwrap_or("?").into(),
            protocol: if ix["protocol"] == "usenet" {
                Protocol::Usenet
            } else {
                Protocol::Torrent
            },
            enabled: ix["enable"].as_bool().unwrap_or(true),
            kinds: kinds_of(ix),
            imported: have.iter().any(|d| same(&d.url, &feed(&url, id))),
            present: true,
        });
    }
    for d in &have {
        if let Some(id) = imported_id(&url, d)
            && !out.iter().any(|e| e.id == id)
        {
            out.push(Entry {
                id,
                name: d.name.clone(),
                protocol: d.protocol,
                enabled: d.enabled,
                kinds: d.kinds.clone(),
                imported: true,
                present: false,
            });
        }
    }
    Ok(out)
}

/// The Prowlarr indexer id of a NOCTURNE indexer made by an import (`{url}/{id}/api`).
fn imported_id(base: &str, d: &IndexerDef) -> Option<u64> {
    d.url
        .trim_end_matches('/')
        .strip_prefix(base)?
        .strip_prefix('/')?
        .strip_suffix("/api")?
        .parse()
        .ok()
}

#[derive(Deserialize, Default)]
pub struct ImportReq {
    #[serde(default)]
    pub ids: Vec<u64>,
    #[serde(default)]
    pub all: bool,
    /// Also disable imported indexers Prowlarr no longer has.
    #[serde(default)]
    pub sync: bool,
}

#[derive(Serialize, Default, Debug)]
pub struct Outcome {
    pub added: Vec<String>,
    /// Already in NOCTURNE, not enabled in Prowlarr's feed list, or with no category NOCTURNE can use.
    pub skipped: Vec<String>,
    pub disabled: Vec<String>,
}

/// Create one NOCTURNE indexer per chosen Prowlarr indexer (`all` or `ids`), using Prowlarr's API key as the indexer's key. `sync` disables imported ones Prowlarr dropped; it adds nothing on its own.
pub async fn import(sh: &Shared, req: &ImportReq) -> Res<Outcome> {
    let (url, key) = stored(sh).ok_or("connect Prowlarr first")?;
    let entries = list(sh).await?;
    let mut out = Outcome::default();
    for e in entries
        .iter()
        .filter(|e| e.present && (req.all || req.ids.contains(&e.id)))
    {
        if e.imported || e.kinds.is_empty() {
            out.skipped.push(e.name.clone());
            continue;
        }
        let def = IndexerDef {
            id: 0,
            name: e.name.clone(),
            protocol: e.protocol,
            url: feed(&url, e.id),
            categories: vec![],
            kinds: e.kinds.clone(),
            enabled: e.enabled,
            priority: 25,
        };
        Engine::save_indexer(sh, def, Some(&key))?;
        out.added.push(e.name.clone());
    }
    if req.sync {
        for d in sh.db.all::<IndexerDef>()? {
            let gone = imported_id(&url, &d)
                .is_some_and(|id| entries.iter().any(|e| e.id == id && !e.present));
            if gone && d.enabled {
                out.disabled.push(d.name.clone());
                Engine::save_indexer(
                    sh,
                    IndexerDef {
                        enabled: false,
                        ..d
                    },
                    None,
                )?;
            }
        }
    }
    Ok(out)
}
