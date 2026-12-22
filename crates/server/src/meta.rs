//! Where unit lists come from: episodes, albums and books (movies have one unit and need no lookup). [`Online`] uses the providers in `nocturne_core::online` (TVmaze, MusicBrainz, Open Library; no keys); tests use [`crate::fake::FakeMeta`].
use crate::module::BoxFut;
use nocturne_arr_types::{Ids, MediaKind};
use nocturne_core::local::LocalBackend;
use nocturne_core::server::{LookupHit, Title, Unit};

pub trait Metadata: Send + Sync + 'static {
    /// The units of a series, artist or author (`id` and `title` 0), with the ids learned on the way.
    fn units<'a>(&'a self, t: &'a Title) -> BoxFut<'a, Result<(Ids, Vec<Unit>), String>>;
    /// Search by name to add a title.
    fn lookup<'a>(
        &'a self,
        kind: MediaKind,
        q: &'a str,
    ) -> BoxFut<'a, Result<Vec<LookupHit>, String>>;
    /// Details and artwork for a scanned library index (cached in the index's own folder). Nothing by default.
    fn enrich<'a>(&'a self, _index: &'a LocalBackend) -> BoxFut<'a, ()> {
        Box::pin(async {})
    }
    /// The TMDB key in use: the one saved in the server's settings, else (on a machine that also runs the app) the app's. Blocking: may read the keyring.
    fn tmdb_key(&self) -> Option<String> {
        None
    }
    /// The server's own key, loaded from its keyring entry at start and after a change in Settings.
    fn set_tmdb_key(&self, _: Option<String>) {}
    /// Ask TMDB whether `key` is accepted.
    fn check_tmdb<'a>(&'a self, _key: &'a str) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

pub struct Online(
    pub nocturne_core::online::Engine,
    std::sync::RwLock<Option<String>>,
);

impl Default for Online {
    fn default() -> Self {
        Self(
            nocturne_core::online::Engine::new(Default::default(), Default::default()),
            Default::default(),
        )
    }
}

impl Metadata for Online {
    fn tmdb_key(&self) -> Option<String> {
        let own = self.1.read().unwrap().clone();
        own.or_else(nocturne_core::online::tmdb_key)
    }

    fn set_tmdb_key(&self, k: Option<String>) {
        *self.1.write().unwrap() = k;
    }

    fn check_tmdb<'a>(&'a self, key: &'a str) -> BoxFut<'a, Result<(), String>> {
        use nocturne_core::online::http::Err;
        Box::pin(async move {
            self.0.validate_tmdb(key).await.map_err(|e| match e {
                Err::Auth => "TMDB refused this key".to_string(),
                _ => "TMDB could not be reached".to_string(),
            })
        })
    }

    fn enrich<'a>(&'a self, index: &'a LocalBackend) -> BoxFut<'a, ()> {
        Box::pin(async move {
            // TMDB only with the user's own key (keyring); TVmaze and MusicBrainz need none.
            let p = nocturne_core::online::Providers {
                tmdb_key: self.tmdb_key(),
                tvmaze: true,
                musicbrainz: true,
            };
            let r = self.0.run(index, &p, |_| {}).await;
            if r.bad_key {
                crate::slog!("details: TMDB refused the key");
            }
        })
    }

    fn lookup<'a>(
        &'a self,
        kind: MediaKind,
        q: &'a str,
    ) -> BoxFut<'a, Result<Vec<LookupHit>, String>> {
        Box::pin(async move {
            // Movies need the user's own TMDB key (the one NOCTURNE's online details use, in the keyring).
            let key = self.tmdb_key();
            self.0
                .search_titles(kind, q, key.as_deref())
                .await
                .map_err(|e| match e {
                    nocturne_core::online::http::Err::Auth if kind == MediaKind::Movie => {
                        "searching movies needs your TMDB key (NOCTURNE settings, online details)"
                            .to_string()
                    }
                    e => format!("metadata search failed: {e:?}"),
                })
        })
    }

    fn units<'a>(&'a self, t: &'a Title) -> BoxFut<'a, Result<(Ids, Vec<Unit>), String>> {
        Box::pin(async move {
            let mut ids = t.ids.clone();
            let err =
                |e: nocturne_core::online::http::Err| format!("metadata lookup failed: {e:?}");
            let units = match t.kind {
                MediaKind::Movie => vec![],
                MediaKind::Series => {
                    let (id, u) = self.0.series_units(&t.ids, &t.name).await.map_err(err)?;
                    ids.tvmaze = Some(id);
                    u
                }
                MediaKind::Music => {
                    let (id, u) = self.0.artist_units(&t.ids, &t.name).await.map_err(err)?;
                    ids.musicbrainz = Some(id);
                    u
                }
                MediaKind::Book => {
                    let (id, u) = self.0.author_units(&t.ids, &t.name).await.map_err(err)?;
                    ids.openlibrary = Some(id);
                    u
                }
            };
            Ok((ids, units))
        })
    }
}
