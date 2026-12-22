//! Module `downloads`: the torrent engine. Off by default; while off no torrent runs and no peer is contacted. Starting it starts `nocturne-torrent` (state under `<data>/torrent`, downloads in `[downloads] dir`) with the section's network settings (port, interface, DHT, LSD, UPnP, queue sizes) and publishes it in [`DlSlot`] for the library module. A config change applies the transfer limits at once; a change of any start-time setting restarts the engine.
use crate::api::{ApiResult, ok};
use crate::dl::{DlSlot, DynDownloader};
use crate::fake::FakeDownloader;
use crate::module::{ApiRouter, BoxFut, Module, Perm};
use crate::real::Torrent;
use crate::state::Shared;
use axum::Json;
use axum::extract::State;
use nocturne_arr_types::{Limits, TorrentStatus};
use nocturne_core::server::DownloadsConfig;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub enum Backend {
    Real,
    /// Tests and `NOCTURNE_SERVER_FAKE=1` debug runs.
    Fake(Arc<FakeDownloader>),
}

pub struct Downloads {
    backend: Backend,
    real: Mutex<Option<Arc<Torrent>>>,
    /// The start-time settings of the running engine.
    started: Mutex<Option<DownloadsConfig>>,
}

impl Downloads {
    pub fn new(backend: Backend) -> Self {
        Self {
            backend,
            real: Mutex::default(),
            started: Mutex::default(),
        }
    }
}

/// What the engine takes only when it starts: everything but the transfer limits and the library's seeding goal.
fn start_settings(c: &DownloadsConfig) -> DownloadsConfig {
    DownloadsConfig {
        enabled: true,
        seed_ratio: 0.0,
        seed_hours: 0,
        after_download: Default::default(),
        delete_files_after_import: false,
        limits: Limits::default(),
        ..c.clone()
    }
}

/// The engine configuration for `[downloads]`. The seeding goal stays with the library (it removes a torrent once its goal is met), so the engine seeds until told.
pub fn engine_config(c: &DownloadsConfig, data: PathBuf, dir: PathBuf) -> nocturne_torrent::Config {
    let mut t = nocturne_torrent::Config::new(data, dir);
    if let Some(p) = c.listen_port {
        t.listen_ports = p..=p;
    }
    t.bind_interface = c
        .bind_interface
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    (t.dht, t.lsd, t.upnp) = (c.dht, c.lsd, c.upnp);
    t.limits = crate::real::torrent_limits(c.limits);
    let n = |v: u32| (v > 0).then_some(v as usize);
    t.max_active_downloads = n(c.max_active_downloads);
    t.max_active_seeds = n(c.max_active_seeds);
    t
}

impl Module for Downloads {
    fn name(&self) -> &'static str {
        "downloads"
    }

    fn routes(&self, r: ApiRouter) -> ApiRouter {
        r.get("", Perm::DownloadsView, list)
            .put("/limits", Perm::DownloadsManage, limits)
    }

    fn start<'a>(&'a self, sh: &'a Shared) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            let cfg = sh.cfg().downloads;
            let dl: Arc<dyn DynDownloader> = match &self.backend {
                Backend::Fake(f) => f.clone(),
                Backend::Real => {
                    let dir = cfg.dir_or_default().ok_or("no download folder")?;
                    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
                    let c = engine_config(&cfg, sh.paths.data.join("torrent"), dir);
                    let t = Arc::new(Torrent(
                        nocturne_torrent::Engine::start(c)
                            .await
                            .map_err(|e| e.to_string())?,
                    ));
                    *self.real.lock().unwrap() = Some(t.clone());
                    t
                }
            };
            *self.started.lock().unwrap() = Some(start_settings(&cfg));
            *sh.ext::<DlSlot>().0.write().unwrap() = Some(dl);
            Ok(())
        })
    }

    fn stop<'a>(&'a self, sh: &'a Shared) -> BoxFut<'a, ()> {
        Box::pin(async move {
            *sh.ext::<DlSlot>().0.write().unwrap() = None;
            *self.started.lock().unwrap() = None;
            let real = self.real.lock().unwrap().take();
            if let Some(t) = real {
                t.0.shutdown().await;
            }
        })
    }

    fn reload<'a>(&'a self, sh: &'a Shared) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            let cfg = sh.cfg().downloads;
            let same = self.started.lock().unwrap().as_ref() == Some(&start_settings(&cfg));
            if !same {
                self.stop(sh).await;
                return self.start(sh).await;
            }
            let dl = sh.ext::<DlSlot>().get()?;
            dl.set_limits(cfg.limits).await.map_err(|e| e.to_string())
        })
    }
}

async fn list(State(sh): State<Shared>) -> ApiResult<Vec<TorrentStatus>> {
    let dl = sh.ext::<DlSlot>().get()?;
    Ok(Json(dl.list().await.map_err(|e| e.to_string())?))
}

async fn limits(State(sh): State<Shared>, Json(l): Json<Limits>) -> ApiResult<Value> {
    let mut c = sh.cfg();
    c.downloads.limits = l;
    sh.save_cfg(c)?;
    // Applies the limits through `reload` (only this section changed).
    sh.modules().apply(&sh).await;
    ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engine_gets_the_sections_network_settings() {
        let d = DownloadsConfig::default();
        let t = engine_config(&d, "/d".into(), "/dl".into());
        assert_eq!((t.dht, t.lsd, t.upnp), (true, false, false), "defaults");
        assert_eq!(t.listen_ports, 6881..=6889);
        assert_eq!((t.bind_interface, t.max_active_downloads), (None, None));
        let c = DownloadsConfig {
            listen_port: Some(51413),
            bind_interface: Some(" wg0 ".into()),
            dht: false,
            lsd: true,
            upnp: true,
            max_active_downloads: 3,
            max_active_seeds: 0,
            limits: Limits {
                down_bps: Some(1000),
                up_bps: None,
            },
            ..d.clone()
        };
        let t = engine_config(&c, "/d".into(), "/dl".into());
        assert_eq!(t.listen_ports, 51413..=51413);
        assert_eq!(t.bind_interface.as_deref(), Some("wg0"));
        assert_eq!((t.dht, t.lsd, t.upnp), (false, true, true));
        assert_eq!(
            (t.max_active_downloads, t.max_active_seeds),
            (Some(3), None)
        );
        assert_eq!(t.limits.download_bps, Some(1000));
        let blank = DownloadsConfig {
            bind_interface: Some("  ".into()),
            ..d
        };
        assert_eq!(
            engine_config(&blank, "/d".into(), "/dl".into()).bind_interface,
            None
        );
    }

    #[test]
    fn only_start_time_settings_restart_the_engine() {
        let d = DownloadsConfig::default();
        let mut limits = d.clone();
        limits.limits.up_bps = Some(5);
        limits.seed_ratio = 3.0;
        assert_eq!(start_settings(&d), start_settings(&limits));
        for changed in [
            DownloadsConfig {
                dht: false,
                ..d.clone()
            },
            DownloadsConfig {
                listen_port: Some(7000),
                ..d.clone()
            },
            DownloadsConfig {
                dir: Some("/x".into()),
                ..d.clone()
            },
        ] {
            assert_ne!(start_settings(&d), start_settings(&changed));
        }
    }
}
