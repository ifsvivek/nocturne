use crate::play::RawSegments;
use crate::{Config, Error, Item, Items, PlayItem, PublicInfo, Result, Segment, Transcode, User};
use reqwest::{Url, header};
use serde::de::DeserializeOwned;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

/// What the latest requests say about the connection (shared by every clone of a `Client`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Ok,
    /// The server answered 401: the token is no longer valid.
    Unauthorized,
    /// No answer (connect error, timeout) or a gateway error.
    Unreachable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageType {
    Primary,
    Backdrop,
    Logo,
    Thumb,
    Banner,
}

impl ImageType {
    fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "Primary",
            Self::Backdrop => "Backdrop",
            Self::Logo => "Logo",
            Self::Thumb => "Thumb",
            Self::Banner => "Banner",
        }
    }
}

/// Extra field every list read asks for so items can be matched across servers (GET parameter only).
const ID_FIELDS: &str = "ProviderIds";

/// The Home rows also feed the hero banner, which shows the overview and the genres.
const HOME_FIELDS: &str = "ProviderIds,Overview,Genres";

/// Parameters for `GET /Items`.
#[derive(Debug, Clone, Default)]
pub struct ItemsQuery {
    pub parent_id: Option<String>,
    /// e.g. `["Movie", "Series"]`.
    pub include_types: Vec<String>,
    /// e.g. `"SortName"`, `"DateCreated"`.
    pub sort_by: Option<String>,
    pub descending: bool,
    pub start_index: Option<u32>,
    pub limit: Option<u32>,
    pub recursive: bool,
    /// Exactly these items (comma-joined `ids`), in whatever order the server returns them.
    pub ids: Vec<String>,
    /// Also ask for each item's genres (a search hit carries none).
    pub genres: bool,
}

impl ItemsQuery {
    fn pairs(&self, user_id: &str) -> Vec<(&'static str, String)> {
        let mut p = vec![("userId", user_id.to_string())];
        if let Some(v) = &self.parent_id {
            p.push(("parentId", v.clone()));
        }
        if !self.include_types.is_empty() {
            p.push(("includeItemTypes", self.include_types.join(",")));
        }
        if let Some(v) = &self.sort_by {
            p.push(("sortBy", v.clone()));
            p.push((
                "sortOrder",
                if self.descending {
                    "Descending"
                } else {
                    "Ascending"
                }
                .into(),
            ));
        }
        if let Some(v) = self.start_index {
            p.push(("startIndex", v.to_string()));
        }
        if let Some(v) = self.limit {
            p.push(("limit", v.to_string()));
        }
        if self.recursive {
            p.push(("recursive", "true".into()));
        }
        if !self.ids.is_empty() {
            p.push(("ids", self.ids.join(",")));
        }
        p.push((
            "fields",
            if self.genres {
                "ProviderIds,Genres"
            } else {
                ID_FIELDS
            }
            .into(),
        ));
        p
    }
}

/// Read-only Jellyfin client. **Strictly GET-only**: every request goes through GET (the private `get` and
/// `image_bytes`); no write verb is reachable from this type (enforced by
/// `tests/readonly.rs`). Write/admin calls belong in the future `crates/jellyfin-admin`
/// crate (explicit UI confirmation, throwaway-server tests only), never here.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    pub(crate) base: Url,
    token: String,
    device_id: String,
    health: Arc<AtomicU8>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base.as_str())
            .field("token", &"<redacted>")
            .finish()
    }
}

impl Client {
    pub fn new(cfg: Config) -> Result<Self> {
        let base = Url::parse(&cfg.base_url)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
            .ok_or_else(|| Error::Config("base_url is not a valid http(s) URL".into()))?;
        let device_id = device_id();
        let mut auth = header::HeaderValue::from_str(&auth_header(&device_id, &cfg.token))
            .map_err(|_| Error::Config("token contains invalid header characters".into()))?;
        auth.set_sensitive(true);
        let mut headers = header::HeaderMap::new();
        headers.insert(header::AUTHORIZATION, auth);
        if let Some((n, v)) = crate::header::for_url(&cfg.base_url) {
            headers.insert(n, v);
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .default_headers(headers)
            .build()
            .map_err(http_err)?;
        Ok(Self {
            http,
            base,
            token: cfg.token,
            device_id,
            health: Arc::new(AtomicU8::new(Health::Ok as u8)),
        })
    }

    /// The connection state as the most recent requests left it.
    pub fn health(&self) -> Health {
        match self.health.load(Ordering::Relaxed) {
            1 => Health::Unauthorized,
            2 => Health::Unreachable,
            _ => Health::Ok,
        }
    }

    /// Record one outcome. 401 sticks (until a new client); an answer clears `Unreachable`.
    fn note(&self, status: Option<u16>) {
        let h = match status {
            Some(401) => Health::Unauthorized,
            Some(502..=504) | None => Health::Unreachable,
            Some(_) if self.health() == Health::Unauthorized => return,
            Some(_) => Health::Ok,
        };
        self.health.store(h as u8, Ordering::Relaxed);
    }

    /// The server's extra header as `Name: value` for mpv (`http-header-fields`), if one is set.
    pub fn extra_header_line(&self) -> Option<String> {
        crate::header::line_for(self.base.as_str())
    }

    /// Full `Authorization` header value, for handing to mpv (`http-header-fields`).
    pub fn auth_header(&self) -> String {
        auth_header(&self.device_id, &self.token)
    }

    // ---- reads ----

    /// `GET /System/Info/Public` (no auth required).
    pub async fn public_info(&self) -> Result<PublicInfo> {
        self.get(&["System", "Info", "Public"], &[]).await
    }

    /// `GET /Users`. API-key auth has no implicit user, so callers pick one id.
    pub async fn users(&self) -> Result<Vec<User>> {
        self.get(&["Users"], &[]).await
    }

    /// First user id on the server.
    pub async fn first_user_id(&self) -> Result<String> {
        self.users()
            .await?
            .into_iter()
            .next()
            .map(|u| u.id)
            .ok_or(Error::NoUsers)
    }

    /// Libraries visible to the user (`GET /UserViews`).
    pub async fn libraries(&self, user_id: &str) -> Result<Items> {
        self.get(&["UserViews"], &[("userId", user_id.to_string())])
            .await
    }

    /// `GET /Items`.
    pub async fn items(&self, user_id: &str, q: &ItemsQuery) -> Result<Items> {
        self.get(&["Items"], &q.pairs(user_id)).await
    }

    /// `GET /Items/{id}` for one user (includes overview).
    pub async fn item(&self, user_id: &str, id: &str) -> Result<Item> {
        self.get(&["Items", id], &[("userId", user_id.to_string())])
            .await
    }

    /// `GET /Shows/{id}/Seasons`.
    pub async fn seasons(&self, user_id: &str, series_id: &str) -> Result<Items> {
        self.get(
            &["Shows", series_id, "Seasons"],
            &[
                ("userId", user_id.to_string()),
                // ChildCount: the episode count of each season tab.
                ("fields", "ProviderIds,ChildCount".into()),
            ],
        )
        .await
    }

    /// `GET /Shows/{id}/Episodes`, optionally limited to one season.
    pub async fn episodes(
        &self,
        user_id: &str,
        series_id: &str,
        season_id: Option<&str>,
    ) -> Result<Items> {
        let mut p = vec![
            ("userId", user_id.to_string()),
            (
                "fields",
                "Overview,PrimaryImageAspectRatio,ProviderIds".into(),
            ),
        ];
        if let Some(s) = season_id {
            p.push(("seasonId", s.to_string()));
        }
        self.get(&["Shows", series_id, "Episodes"], &p).await
    }

    /// Items the user can resume (`GET /UserItems/Resume`), most recent first.
    pub async fn resume(&self, user_id: &str, limit: u32) -> Result<Items> {
        self.get(
            &["UserItems", "Resume"],
            &[
                ("userId", user_id.to_string()),
                ("limit", limit.to_string()),
                ("mediaTypes", "Video".into()),
                ("fields", HOME_FIELDS.into()),
            ],
        )
        .await
    }

    /// Recently added items of a library (`GET /Items/Latest`, a bare array). With grouping on (the
    /// server default) new episodes of a show collapse into that show, as in Jellyfin Web.
    pub async fn latest(&self, user_id: &str, parent_id: &str, limit: u32) -> Result<Vec<Item>> {
        self.get(
            &["Items", "Latest"],
            &[
                ("userId", user_id.to_string()),
                ("parentId", parent_id.to_string()),
                ("limit", limit.to_string()),
                ("groupItems", "true".into()),
                ("fields", HOME_FIELDS.into()),
            ],
        )
        .await
    }

    /// Next unwatched episode of each series being followed (`GET /Shows/NextUp`).
    pub async fn next_up(&self, user_id: &str, limit: u32) -> Result<Items> {
        self.get(&["Shows", "NextUp"], &next_up_pairs(user_id, limit))
            .await
    }

    /// Episodes with a premiere date from yesterday on, oldest first (`GET /Shows/Upcoming`), one page. `LocationType` tells a file on disk from a missing (virtual) episode.
    pub async fn upcoming(&self, user_id: &str, start: u32, limit: u32) -> Result<Items> {
        self.get(
            &["Shows", "Upcoming"],
            &[
                ("userId", user_id.to_string()),
                ("startIndex", start.to_string()),
                ("limit", limit.to_string()),
                (
                    "fields",
                    "ProviderIds,Overview,PremiereDate,LocationType".into(),
                ),
            ],
        )
        .await
    }

    /// The next unwatched episode of one series (`GET /Shows/NextUp?seriesId=`), at most one item.
    pub async fn series_next_up(&self, user_id: &str, series_id: &str) -> Result<Items> {
        let mut pairs = next_up_pairs(user_id, 1).to_vec();
        pairs.push(("seriesId", series_id.to_string()));
        self.get(&["Shows", "NextUp"], &pairs).await
    }

    /// Authenticated image download (GET). The URL is built here from the item id, so the
    /// auth header can only ever go to the configured server.
    pub async fn image_bytes(
        &self,
        id: &str,
        kind: ImageType,
        max_width: Option<u32>,
        tag: Option<&str>,
    ) -> Result<Vec<u8>> {
        let url = Url::parse(&self.image_url(id, kind, max_width, tag))
            .map_err(|_| Error::Config("image url".into()))?;
        self.fetch(url).await
    }

    /// Authenticated GET of a user's profile picture (see [`Client::user_image_url`]).
    pub async fn user_image_bytes(&self, user_id: &str, size: u32, tag: &str) -> Result<Vec<u8>> {
        let url = Url::parse(&self.user_image_url(user_id, size, tag))
            .map_err(|_| Error::Config("image url".into()))?;
        self.fetch(url).await
    }

    /// Authenticated binary GET of a URL built by this client.
    pub(crate) async fn fetch(&self, url: Url) -> Result<Vec<u8>> {
        let path = url.path().to_string();
        let resp = self.send(url, path).await?;
        Ok(resp.bytes().await.map_err(http_err)?.to_vec())
    }

    /// `GET /Items/{id}`: media sources/streams and trickplay info (player reads).
    pub async fn play_item(&self, user_id: &str, id: &str) -> Result<PlayItem> {
        self.get(&["Items", id], &[("userId", user_id.to_string())])
            .await
    }

    /// `GET /MediaSegments/{id}` (intro/outro ranges). Servers without the API yield no segments.
    pub async fn media_segments(&self, id: &str) -> Vec<Segment> {
        self.get::<RawSegments>(&["MediaSegments", id], &[])
            .await
            .map(RawSegments::into_segments)
            .unwrap_or_default()
    }

    /// One trickplay tile sheet (JPEG) for `width`, sheet number `index`.
    pub async fn trickplay_tile(
        &self,
        id: &str,
        width: u32,
        index: u32,
        source_id: &str,
    ) -> Result<Vec<u8>> {
        let url = Url::parse(&self.trickplay_url(id, width, index, source_id))
            .map_err(|_| Error::Config("trickplay url".into()))?;
        let path = url.path().to_string();
        let resp = self.send(url, path).await?;
        Ok(resp.bytes().await.map_err(http_err)?.to_vec())
    }

    /// `GET /Items/{id}/Download`: the original file, from byte `from` on (HTTP Range) when it is not 0.
    /// The caller streams the body (`Response::chunk`). A user without download permission gets 403.
    pub async fn download(&self, id: &str, from: u64) -> Result<reqwest::Response> {
        let url = self.url(&["Items", id, "Download"], &[]);
        let path = url.path().to_string();
        // The client-wide 15 s timeout would end a long transfer; stalls are the caller's to detect.
        let mut rb = self.http.get(url).timeout(Duration::from_secs(24 * 3600));
        if from > 0 {
            rb = rb.header(header::RANGE, format!("bytes={from}-"));
        }
        self.send_with(rb, path).await
    }

    /// One text subtitle track as SRT, for keeping next to an offline copy.
    pub async fn subtitle_bytes(&self, id: &str, source_id: &str, index: i64) -> Result<Vec<u8>> {
        let url = Url::parse(&self.subtitle_url(id, source_id, index))
            .map_err(|_| Error::Config("subtitle url".into()))?;
        let path = url.path().to_string();
        let resp = self.send(url, path).await?;
        Ok(resp.bytes().await.map_err(http_err)?.to_vec())
    }

    // ---- URL builders (pure, no network) ----

    /// `/Videos/{id}/Trickplay/{width}/{index}.jpg`; no credentials in the URL.
    pub fn trickplay_url(&self, id: &str, width: u32, index: u32, source_id: &str) -> String {
        self.url(
            &[
                "Videos",
                id,
                "Trickplay",
                &width.to_string(),
                &format!("{index}.jpg"),
            ],
            &[("mediaSourceId", source_id.to_string())],
        )
        .into()
    }

    /// HLS transcode URL (`/Videos/{id}/master.m3u8`); auth goes in a header, never the URL.
    pub fn transcode_url(&self, id: &str, t: &Transcode) -> String {
        let mut p = t.pairs();
        p.push(("DeviceId", self.device_id.clone()));
        self.url(&["Videos", id, "master.m3u8"], &p).into()
    }

    /// Stream URL of one subtitle track as SRT (for external loading into mpv); no credentials.
    pub fn subtitle_url(&self, id: &str, source_id: &str, index: i64) -> String {
        self.url(
            &[
                "Videos",
                id,
                source_id,
                "Subtitles",
                &index.to_string(),
                "0",
                "Stream.srt",
            ],
            &[],
        )
        .into()
    }

    /// `/Items/{id}/Images/{type}` with optional width cap and cache-busting tag.
    /// The URL carries no credentials.
    pub fn image_url(
        &self,
        id: &str,
        kind: ImageType,
        max_width: Option<u32>,
        tag: Option<&str>,
    ) -> String {
        self.image_url_bounded(id, kind, max_width, None, tag)
    }

    /// Like [`Client::image_url`] with a height cap too (the server keeps the aspect ratio inside both bounds).
    pub fn image_url_bounded(
        &self,
        id: &str,
        kind: ImageType,
        max_width: Option<u32>,
        max_height: Option<u32>,
        tag: Option<&str>,
    ) -> String {
        let mut p = vec![];
        if let Some(w) = max_width {
            p.push(("maxWidth", w.to_string()));
        }
        if let Some(h) = max_height {
            p.push(("maxHeight", h.to_string()));
        }
        if let Some(t) = tag {
            p.push(("tag", t.to_string()));
        }
        self.url(&["Items", id, "Images", kind.as_str()], &p).into()
    }

    /// `/Users/{id}/Images/Primary` (profile picture) cropped to a `size` square, with the user's
    /// `PrimaryImageTag` as cache buster. The URL carries no credentials.
    pub fn user_image_url(&self, user_id: &str, size: u32, tag: &str) -> String {
        let p = [
            ("fillWidth", size.to_string()),
            ("fillHeight", size.to_string()),
            ("tag", tag.to_string()),
        ];
        self.url(&["Users", user_id, "Images", "Primary"], &p)
            .into()
    }

    /// Direct-play URL (`/Videos/{id}/stream?static=true`) with NO credentials.
    /// Preferred for mpv: pass [`Client::auth_header`] via `http-header-fields`, so the
    /// token never appears in the URL, mpv's log/playlist/`path` property, or process args.
    pub fn stream_url(&self, id: &str) -> String {
        self.url(&["Videos", id, "stream"], &[("static", "true".into())])
            .into()
    }

    /// Same as [`Client::stream_url`] plus `api_key=<token>`. Simpler (works with any
    /// player, no header plumbing) but the token is embedded in the URL and will leak
    /// into logs, `ps` output and history. Treat the returned string as a secret.
    pub fn stream_url_with_key(&self, id: &str) -> String {
        self.url(
            &["Videos", id, "stream"],
            &[("static", "true".into()), ("api_key", self.token.clone())],
        )
        .into()
    }

    // ---- internals ----

    /// Infallible: `base` was validated in `new`; segments are percent-encoded.
    pub(crate) fn url(&self, segs: &[&str], pairs: &[(&str, String)]) -> Url {
        let mut u = self.base.clone();
        u.path_segments_mut()
            .expect("http(s) base can have path segments")
            .pop_if_empty()
            .extend(segs);
        if !pairs.is_empty() {
            u.query_pairs_mut().extend_pairs(pairs);
        }
        u
    }

    /// One GET: records the outcome for `health()`, and turns a non-2xx answer into `Error::Status`.
    pub(crate) async fn send(&self, url: Url, path: String) -> Result<reqwest::Response> {
        self.send_with(self.http.get(url), path).await
    }

    async fn send_with(
        &self,
        rb: reqwest::RequestBuilder,
        path: String,
    ) -> Result<reqwest::Response> {
        let resp = rb.send().await.map_err(|e| {
            if e.is_connect() || e.is_timeout() {
                self.note(None);
            }
            http_err(e)
        })?;
        let status = resp.status();
        self.note(Some(status.as_u16()));
        if !status.is_success() {
            return Err(Error::Status {
                status: status.as_u16(),
                path,
            });
        }
        Ok(resp)
    }

    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        segs: &[&str],
        pairs: &[(&str, String)],
    ) -> Result<T> {
        let url = self.url(segs, pairs);
        let path = url.path().to_string();
        let resp = self.send(url, path).await?;
        resp.json().await.map_err(http_err)
    }
}

// Strip the URL from errors so nothing URL-borne (ids, api_key) lands in logs.
fn next_up_pairs(user_id: &str, limit: u32) -> [(&'static str, String); 3] {
    [
        ("userId", user_id.into()),
        ("limit", limit.to_string()),
        ("fields", HOME_FIELDS.into()),
    ]
}

pub(crate) fn http_err(e: reqwest::Error) -> Error {
    Error::Http(e.without_url())
}

fn auth_header(device_id: &str, token: &str) -> String {
    format!(
        "MediaBrowser Client=\"NOCTURNE\", Device=\"Linux\", DeviceId=\"{device_id}\", Version=\"{}\", Token=\"{token}\"",
        env!("CARGO_PKG_VERSION")
    )
}

/// Stable per-machine id: derived from /etc/machine-id (prefix only), else a fixed fallback.
fn device_id() -> String {
    if let Some(d) = std::env::var("NOCTURNE_DEVICE_ID")
        .ok()
        .filter(|d| !d.is_empty())
    {
        return d;
    }
    let id = std::fs::read_to_string("/etc/machine-id").unwrap_or_default();
    let id: String = id.trim().chars().take(12).collect();
    format!("nocturne-{}", if id.is_empty() { "unknown" } else { &id })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client() -> Client {
        Client::new(Config {
            base_url: "http://jf.test:8096".into(),
            token: "tok123".into(),
        })
        .unwrap()
    }

    #[test]
    fn health_follows_outcomes() {
        let c = client();
        assert_eq!(c.health(), Health::Ok);
        c.note(None);
        assert_eq!(c.health(), Health::Unreachable);
        c.note(Some(404)); // an answer, even a miss, means the server is there
        assert_eq!(c.health(), Health::Ok);
        c.note(Some(503));
        assert_eq!(c.health(), Health::Unreachable);
        c.note(Some(401));
        assert_eq!(c.health(), Health::Unauthorized);
        c.note(Some(200));
        assert_eq!(c.health(), Health::Unauthorized, "401 sticks");
        assert_eq!(c.clone().health(), Health::Unauthorized, "shared by clones");
    }

    #[test]
    fn auth_header_format() {
        let h = auth_header("dev", "tok");
        assert_eq!(
            h,
            format!(
                "MediaBrowser Client=\"NOCTURNE\", Device=\"Linux\", DeviceId=\"dev\", Version=\"{}\", Token=\"tok\"",
                env!("CARGO_PKG_VERSION")
            )
        );
    }

    #[test]
    fn debug_redacts_token() {
        let d = format!("{:?}", client());
        assert!(!d.contains("tok123"));
    }

    #[test]
    fn image_urls() {
        let c = client();
        assert_eq!(
            c.image_url("abc", ImageType::Primary, Some(300), Some("t1")),
            "http://jf.test:8096/Items/abc/Images/Primary?maxWidth=300&tag=t1"
        );
        assert_eq!(
            c.image_url("abc", ImageType::Logo, None, None),
            "http://jf.test:8096/Items/abc/Images/Logo"
        );
        assert_eq!(
            c.image_url_bounded("abc", ImageType::Logo, Some(600), Some(200), Some("t")),
            "http://jf.test:8096/Items/abc/Images/Logo?maxWidth=600&maxHeight=200&tag=t"
        );
    }

    #[test]
    fn user_image_urls() {
        assert_eq!(
            client().user_image_url("u1", 96, "t9"),
            "http://jf.test:8096/Users/u1/Images/Primary?fillWidth=96&fillHeight=96&tag=t9"
        );
    }

    #[test]
    fn stream_urls() {
        let c = client();
        let plain = c.stream_url("abc");
        assert_eq!(plain, "http://jf.test:8096/Videos/abc/stream?static=true");
        assert!(!plain.contains("tok123"));
        assert!(c.stream_url_with_key("abc").ends_with("&api_key=tok123"));
    }

    #[test]
    fn transcode_and_trickplay_urls_carry_no_token() {
        let c = client();
        let t = Transcode {
            source_id: "s1".into(),
            video_bitrate: Some(4_000_000),
            max_height: Some(720),
            max_audio_channels: Some(2),
            play_session: "ps".into(),
            ..Default::default()
        };
        let u = c.transcode_url("abc", &t);
        assert!(u.starts_with("http://jf.test:8096/Videos/abc/master.m3u8?MediaSourceId=s1&"));
        assert!(u.contains("VideoBitrate=4000000") && u.contains("MaxHeight=720"));
        assert!(!u.contains("tok123") && !u.contains("api_key"));
        assert!(!u.contains("AllowVideoStreamCopy"));
        let t2 = Transcode {
            allow_copy: true,
            ..t
        };
        assert!(
            c.transcode_url("abc", &t2)
                .contains("AllowVideoStreamCopy=true")
        );
        assert_eq!(
            c.trickplay_url("abc", 320, 2, "s1"),
            "http://jf.test:8096/Videos/abc/Trickplay/320/2.jpg?mediaSourceId=s1"
        );
        assert_eq!(
            c.subtitle_url("abc", "s1", 3),
            "http://jf.test:8096/Videos/abc/s1/Subtitles/3/0/Stream.srt"
        );
    }

    #[test]
    fn play_item_and_segments_parse() {
        let j = r#"{"MediaSources":[{"Id":"s1","Container":"mkv","Bitrate":8000000,"MediaStreams":[
            {"Index":0,"Type":"Video","Height":1080},
            {"Index":1,"Type":"Audio","Language":"jpn","Channels":6,"IsDefault":true},
            {"Index":2,"Type":"Subtitle","Language":"eng","IsExternal":true,"IsTextSubtitleStream":true}]}],
            "Trickplay":{"s1":{"320":{"Width":320,"Height":180,"TileWidth":10,"TileHeight":10,"ThumbnailCount":90,"Interval":10000},
            "640":{"Width":640,"Height":360,"TileWidth":5,"TileHeight":5,"ThumbnailCount":90,"Interval":10000}}}}"#;
        let p: PlayItem = serde_json::from_str(j).unwrap();
        assert_eq!(p.media_sources[0].media_streams.len(), 3);
        assert!(p.media_sources[0].media_streams[2].is_external);
        assert_eq!(p.trickplay_for(400).unwrap().1.width, 320);
        assert_eq!(p.trickplay_for(1000).unwrap().1.width, 640);
        assert_eq!(
            p.trickplay_for(100).unwrap().1.width,
            320,
            "narrowest when all too wide"
        );
        assert!(PlayItem::default().trickplay_for(400).is_none());
        let s: RawSegments = serde_json::from_str(
            r#"{"Items":[{"Type":"Intro","StartTicks":10,"EndTicks":50},{"Type":"Outro","StartTicks":5,"EndTicks":5},{"Type":"Weird","StartTicks":1,"EndTicks":2}]}"#,
        )
        .unwrap();
        let v = s.into_segments();
        assert_eq!(v.len(), 2, "empty segment dropped");
        assert_eq!(v[0].kind, crate::SegmentKind::Intro);
        assert_eq!(v[1].kind, crate::SegmentKind::Unknown);
    }

    #[test]
    fn invalid_base_url_is_config_error() {
        for bad in ["not a url", "", "ftp://h", "mailto:a@b"] {
            let r = Client::new(Config {
                base_url: bad.into(),
                token: "t".into(),
            });
            assert!(matches!(r, Err(Error::Config(_))), "{bad}");
        }
    }

    #[test]
    fn path_segments_are_encoded() {
        let c = client();
        assert_eq!(
            c.stream_url("a/b?c#d e"),
            "http://jf.test:8096/Videos/a%2Fb%3Fc%23d%20e/stream?static=true"
        );
        let c = Client::new(Config {
            base_url: "http://h/jf/".into(),
            token: "t".into(),
        })
        .unwrap();
        assert_eq!(c.stream_url("x"), "http://h/jf/Videos/x/stream?static=true");
    }

    #[test]
    fn items_query_pairs() {
        let q = ItemsQuery {
            parent_id: Some("p".into()),
            include_types: vec!["Movie".into(), "Series".into()],
            sort_by: Some("SortName".into()),
            descending: true,
            start_index: Some(20),
            limit: Some(10),
            recursive: true,
            ids: vec!["a".into(), "b".into()],
            genres: false,
        };
        let s: Vec<String> = q
            .pairs("u")
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        assert_eq!(
            s,
            [
                "userId=u",
                "parentId=p",
                "includeItemTypes=Movie,Series",
                "sortBy=SortName",
                "sortOrder=Descending",
                "startIndex=20",
                "limit=10",
                "recursive=true",
                "ids=a,b",
                "fields=ProviderIds"
            ]
        );
        assert_eq!(ItemsQuery::default().pairs("u").len(), 2);
    }

    #[test]
    fn deserializes_resume_fields() {
        let j = r#"{"Items":[{"Id":"1","Type":"Episode","RunTimeTicks":36000000000,
            "Genres":["Drama","Noir"],"BackdropImageTags":["b1"],
            "UserData":{"PlaybackPositionTicks":6000000000,"Played":false,"Key":"x"}},{"Id":"2"}]}"#;
        let r: Items = serde_json::from_str(j).unwrap();
        let a = &r.items[0];
        assert_eq!(a.genres, ["Drama", "Noir"]);
        assert_eq!(a.backdrop_image_tags, ["b1"]);
        assert_eq!(a.run_time_ticks, Some(36_000_000_000));
        let u = a.user_data.as_ref().unwrap();
        assert_eq!(
            (u.playback_position_ticks, u.played),
            (6_000_000_000, false)
        );
        assert!(r.items[1].user_data.is_none() && r.items[1].genres.is_empty());
    }

    #[test]
    fn deserializes_tolerantly() {
        let j = r#"{"Items":[{"Id":"1","Name":"N","Type":"Episode","IndexNumber":3,
            "ImageTags":{"Primary":"tg"},"SomethingNew":{"x":1}},{"Id":"2"}],"TotalRecordCount":2,"Extra":0}"#;
        let r: Items = serde_json::from_str(j).unwrap();
        assert_eq!(r.total_record_count, 2);
        assert_eq!(r.items[0].kind, "Episode");
        assert_eq!(r.items[0].index_number, Some(3));
        assert_eq!(r.items[0].image_tags["Primary"], "tg");
        assert_eq!(r.items[1].name, "");
        let p: PublicInfo = serde_json::from_str(r#"{"ServerName":"s","Version":"10"}"#).unwrap();
        assert_eq!(p.version, "10");
    }

    #[test]
    fn next_up_request_and_fixture() {
        assert_eq!(
            next_up_pairs("u1", 12).map(|(k, v)| format!("{k}={v}")),
            [
                "userId=u1",
                "limit=12",
                "fields=ProviderIds,Overview,Genres"
            ]
        );
        let j = r#"{"Items":[{"Id":"e9","Name":"Pilot","Type":"Episode","SeriesName":"Invented Show",
            "ParentIndexNumber":2,"IndexNumber":9,"ImageTags":{"Primary":"t"},"New":1}],"TotalRecordCount":1}"#;
        let r: Items = serde_json::from_str(j).unwrap();
        let e = &r.items[0];
        assert_eq!(
            (
                e.parent_index_number,
                e.index_number,
                e.series_name.as_deref()
            ),
            (Some(2), Some(9), Some("Invented Show"))
        );
    }
}
