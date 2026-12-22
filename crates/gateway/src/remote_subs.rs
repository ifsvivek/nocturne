//! Subtitle search and download for Jellyfin apps (`/Items/{id}/RemoteSearch/Subtitles/...`) and deletion of downloaded ones (`DELETE /Videos/{id}/Subtitles/{index}`), for local items only.
//!
//! The gateway holds no key and no provider code: the embedding server installs a [`Provider`] in the [`Slot`] (`state.ext::<Slot>()`); without one searching answers an empty list and downloading is refused. Downloaded files go to the library's own data directory (`<index>/subtitles/<item>/<language>.<n>.<ext>`, never next to the media) and are listed as external tracks by `transcode::local_media`. Only an account that may manage the server's gateway (or owns the shared state) searches, downloads or deletes, because every download spends the owner's provider quota; an item the account may not see answers 404.
use crate::idmap::Gid;
use crate::local_dto::{self, Target};
use crate::policy::BoxFut;
use crate::server::{Access, Routes};
use crate::state::State;
use axum::Json;
use axum::extract::{Path, State as St};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use nocturne_core::online::subs::{Hit, Query, two_letter};
use nocturne_core::source::SourceId;
use nocturne_local::{Kind, LocalId};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, RwLock};

/// The subtitle source behind the routes. Installed by the host; it keeps the key and the limits.
pub trait Provider: Send + Sync {
    fn name(&self) -> &'static str;
    /// A key is set: searching can work.
    fn can_search(&self) -> bool;
    fn search<'a>(&'a self, q: &'a Query) -> BoxFut<'a, Result<Vec<Hit>, String>>;
    /// The file of a hit the provider listed (the text of a subtitle, at most a few MB).
    fn fetch<'a>(&'a self, h: &'a Hit) -> BoxFut<'a, Result<Vec<u8>, String>>;
}

/// The provider and the hits of the latest searches: a download names a hit by its id, and only an id this gateway listed is taken (nothing a client types reaches a file name or the provider).
#[derive(Default)]
pub struct Slot {
    provider: RwLock<Option<Arc<dyn Provider>>>,
    recent: Mutex<VecDeque<Hit>>,
}

const RECENT: usize = 500;

impl Slot {
    pub fn set(&self, p: Option<Arc<dyn Provider>>) {
        *self.provider.write().unwrap() = p;
    }
    fn get(&self) -> Option<Arc<dyn Provider>> {
        self.provider.read().unwrap().clone()
    }
    fn remember(&self, hits: &[Hit]) {
        let mut r = self.recent.lock().unwrap();
        for h in hits {
            r.retain(|x| x.file_id != h.file_id);
            r.push_back(h.clone());
        }
        while r.len() > RECENT {
            r.pop_front();
        }
    }
    fn listed(&self, id: &str) -> Option<Hit> {
        let id: u64 = id.parse().ok()?;
        self.recent
            .lock()
            .unwrap()
            .iter()
            .find(|h| h.file_id == id)
            .cloned()
    }
}

/// The three-letter code Jellyfin shows for a two-letter one.
fn three_letter(code: &str) -> String {
    nocturne_core::video::LANGUAGES
        .iter()
        .find(|(_, cs)| cs.contains(&code))
        .and_then(|(_, cs)| cs.iter().find(|c| c.len() == 3))
        .map_or_else(|| code.to_string(), |c| (*c).to_string())
}

fn may_manage() -> bool {
    crate::policy::current().is_none_or(|a| a.admin || a.shared)
}

fn status(c: StatusCode, msg: &str) -> Response {
    (c, msg.to_string()).into_response()
}

/// A local file item the account may see.
struct Target1 {
    src: SourceId,
    lid: LocalId,
    member: String,
}

async fn target(st: &State, item: &str) -> Result<Target1, Box<Response>> {
    if !may_manage() {
        return Err(Box::new(status(
            StatusCode::FORBIDDEN,
            "Subtitles are managed by the server's administrators",
        )));
    }
    let nf = || Box::new(status(StatusCode::NOT_FOUND, ""));
    let (gid, members): (Gid, _) = st.ids.resolve_str(item).ok_or_else(nf)?;
    // Hidden from this account (parental limit, tags): the same answer as a missing item.
    crate::items::detail(st, gid, None).await.ok_or_else(nf)?;
    members
        .iter()
        .filter(|m| m.source == local_dto::SRC)
        .find_map(|m| match local_dto::parse_member(&m.id)? {
            Target::File(src, lid) => Some(Target1 {
                src,
                lid,
                member: m.id.clone(),
            }),
            _ => None,
        })
        .ok_or_else(nf)
}

/// What to ask the provider for a movie or an episode: names and numbers only, never a path or a file hash. `lang`: any code of the language table.
pub fn query_for(v: &nocturne_local::View, lang: &str) -> Option<Query> {
    let langs = vec![two_letter(&lang.to_ascii_lowercase())];
    match v.kind {
        Kind::Movie => Some(Query {
            title: v.title.clone(),
            year: v.year.map(u32::from),
            imdb: v
                .ids
                .imdb
                .as_deref()
                .map(|i| i.trim_start_matches("tt").to_string())
                .filter(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_digit())),
            langs,
            ..Default::default()
        }),
        Kind::Episode => Some(Query {
            title: v.show.clone()?,
            season: v.season,
            episode: v.episode,
            langs,
            ..Default::default()
        }),
        _ => None,
    }
}

fn query_of(st: &State, t: &Target1, lang: &str) -> Option<Query> {
    query_for(
        &local_dto::with_lib(st, t.src, |lib| lib.view(t.lid))??,
        lang,
    )
}

fn info(p: &dyn Provider, h: &Hit) -> Value {
    let ext = h
        .file_name
        .rsplit_once('.')
        .map_or("srt", |(_, e)| e)
        .to_ascii_lowercase();
    json!({
        "ThreeLetterISOLanguageName": three_letter(&h.language),
        "Id": h.file_id.to_string(),
        "ProviderName": p.name(),
        "Name": if h.release.is_empty() { &h.file_name } else { &h.release },
        "Format": ext,
        "Author": null,
        "Comment": null,
        "DateCreated": null,
        "CommunityRating": h.rating,
        "DownloadCount": h.downloads,
        "IsHashMatch": false,
        "AiTranslated": false,
        "MachineTranslated": false,
        "Forced": false,
        "HearingImpaired": h.hearing_impaired,
    })
}

/// `GET /Items/{itemId}/RemoteSearch/Subtitles/{language}`: what the provider has for this movie or episode in that language. `isPerfectMatch` is ignored: no file hash is ever sent.
async fn search(St(st): St<State>, Path((item, lang)): Path<(String, String)>) -> Response {
    let t = match target(&st, &item).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let slot = st.ext::<Slot>();
    let Some(p) = slot.get().filter(|p| p.can_search()) else {
        return Json(json!([])).into_response();
    };
    let (st2, lang2) = (st.clone(), lang.clone());
    let q = tokio::task::spawn_blocking(move || query_of(&st2, &t, &lang2))
        .await
        .ok()
        .flatten();
    let Some(q) = q else {
        return Json(json!([])).into_response();
    };
    match p.search(&q).await {
        Ok(hits) => {
            slot.remember(&hits);
            Json(Value::Array(hits.iter().map(|h| info(&*p, h)).collect())).into_response()
        }
        Err(e) => status(StatusCode::BAD_GATEWAY, &e),
    }
}

/// The file name a download is kept under: `<language>.<n>[.hi].<ext>`, the first free number.
pub fn file_name(h: &Hit, taken: &[std::path::PathBuf]) -> String {
    let ext = h
        .file_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .filter(|e| matches!(e.as_str(), "srt" | "ass" | "ssa" | "vtt"))
        .unwrap_or_else(|| "srt".into());
    let lang: String = three_letter(&h.language.to_ascii_lowercase())
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(8)
        .collect();
    let lang = if lang.is_empty() { "und".into() } else { lang };
    let hi = if h.hearing_impaired { ".hi" } else { "" };
    let used = |n: u32| {
        taken.iter().any(|p| {
            p.file_name()
                .and_then(|f| f.to_str())
                .is_some_and(|f| f.starts_with(&format!("{lang}.{n}.")))
        })
    };
    let n = (1..).find(|n| !used(*n)).unwrap_or(1);
    format!("{lang}.{n}{hi}.{ext}")
}

/// `POST /Items/{itemId}/RemoteSearch/Subtitles/{subtitleId}`: fetch it and keep it in the library's data directory.
async fn download(St(st): St<State>, Path((item, id)): Path<(String, String)>) -> Response {
    let t = match target(&st, &item).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let slot = st.ext::<Slot>();
    let Some(p) = slot.get().filter(|p| p.can_search()) else {
        return status(
            StatusCode::SERVICE_UNAVAILABLE,
            "No subtitle provider is set up on this server",
        );
    };
    let Some(hit) = slot.listed(&id) else {
        return status(StatusCode::NOT_FOUND, "Search for subtitles first");
    };
    let bytes = match p.fetch(&hit).await {
        Ok(b) => b,
        Err(e) => return status(StatusCode::BAD_GATEWAY, &e),
    };
    // A subtitle is text; a binary answer is not one.
    if bytes.is_empty() || bytes[..bytes.len().min(2048)].contains(&0) {
        return status(
            StatusCode::BAD_GATEWAY,
            "The provider did not send a subtitle",
        );
    }
    let saved = tokio::task::spawn_blocking(move || {
        local_dto::with_lib(&st, t.src, |lib| {
            let name = file_name(&hit, &lib.subtitles(t.lid));
            lib.save_subtitle(t.lid, &name, &bytes).is_ok()
        })
    })
    .await;
    match saved {
        Ok(Some(true)) => StatusCode::NO_CONTENT.into_response(),
        _ => status(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The subtitle could not be saved",
        ),
    }
}

/// `GET /Providers/Subtitles/Subtitles/{subtitleId}`: the file of a listed hit, not kept.
async fn fetch(St(st): St<State>, Path(id): Path<String>) -> Response {
    if !may_manage() {
        return status(StatusCode::FORBIDDEN, "");
    }
    let slot = st.ext::<Slot>();
    let (Some(p), Some(hit)) = (slot.get(), slot.listed(&id)) else {
        return status(StatusCode::NOT_FOUND, "");
    };
    match p.fetch(&hit).await {
        Ok(b) => (
            [
                (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
            ],
            b,
        )
            .into_response(),
        Err(e) => status(StatusCode::BAD_GATEWAY, &e),
    }
}

/// `DELETE /Videos/{itemId}/Subtitles/{index}`: only a subtitle the library downloaded (a file in its data directory). A file next to the video, or a track inside it, is never touched.
async fn remove(St(st): St<State>, Path((item, index)): Path<(String, u32)>) -> Response {
    let t = match target(&st, &item).await {
        Ok(t) => t,
        Err(r) => return *r,
    };
    let Some((_, media)) = crate::transcode::resolve(&st, t.src, &t.member).await else {
        return status(StatusCode::NOT_FOUND, "");
    };
    let Some(file) = media.stream(index).and_then(|s| s.external.clone()) else {
        return status(StatusCode::NOT_FOUND, "");
    };
    let own = local_dto::dir(&st, t.src).join("subtitles");
    let gone = tokio::task::spawn_blocking(move || {
        let (file, own) = (
            std::fs::canonicalize(file).ok()?,
            std::fs::canonicalize(own).ok()?,
        );
        file.starts_with(&own)
            .then(|| std::fs::remove_file(file).is_ok())
    })
    .await
    .ok()
    .flatten();
    match gone {
        Some(true) => StatusCode::NO_CONTENT.into_response(),
        Some(false) => status(
            StatusCode::INTERNAL_SERVER_ERROR,
            "The file could not be deleted",
        ),
        None => status(
            StatusCode::FORBIDDEN,
            "Only subtitles downloaded by the server can be deleted",
        ),
    }
}

pub fn routes(r: Routes) -> Routes {
    // One pattern: the last segment is the language for a search and the subtitle's id for a download.
    r.add(
        "/Items/{itemId}/RemoteSearch/Subtitles/{languageOrId}",
        Access::Auth,
        get(search).post(download),
    )
    .add(
        "/Providers/Subtitles/Subtitles/{subtitleId}",
        Access::Auth,
        get(fetch),
    )
    .add(
        "/Videos/{itemId}/Subtitles/{index}",
        Access::Auth,
        delete(remove),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(lang: &str, hi: bool, name: &str) -> Hit {
        Hit {
            file_id: 7,
            language: lang.into(),
            release: String::new(),
            rating: 0.0,
            downloads: 0,
            hearing_impaired: hi,
            file_name: name.into(),
        }
    }

    #[test]
    fn names_are_language_and_number_with_a_safe_extension() {
        let taken = vec![std::path::PathBuf::from("/x/eng.1.srt")];
        assert_eq!(file_name(&hit("en", false, "a.srt"), &taken), "eng.2.srt");
        assert_eq!(file_name(&hit("fr", true, "a.ass"), &taken), "fra.1.hi.ass");
        assert_eq!(
            file_name(&hit("en", false, "../../x.exe"), &[]),
            "eng.1.srt"
        );
        assert_eq!(file_name(&hit("../x", false, "a.vtt"), &[]), "x.1.vtt");
        assert_eq!(file_name(&hit("", false, "a.srt"), &[]), "und.1.srt");
        assert_eq!(three_letter("en"), "eng");
        assert_eq!(three_letter("xx"), "xx");
    }
}
