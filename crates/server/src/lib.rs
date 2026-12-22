//! `nocturne-server`: one headless process, one systemd user unit (docs/dev/SERVER_PLAN.md). Independently enabled modules ([`module::Module`]) behind one REST + WebSocket API (docs/api/openapi.yaml) on TCP and on a unix socket; state in one redb file ([`db`]), configuration in `server.toml`, secrets in the keyring. The same binary is the CLI.
pub mod activity;
pub mod admin;
/// The server's release version (its own, not the app's).
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The REST API generation in `/health` and `/status`. Bump it only for a breaking API change; the app shows a clear message for a generation outside its `nocturne_core::server_client::API_MIN..=API_MAX`.
pub const API_VERSION: u32 = 1;

pub mod api;
pub mod art;
pub mod auth;
pub mod cli;
pub mod db;
pub mod decide;
pub mod dl;
pub mod fake;
pub mod http;
pub mod import;
pub mod jfweb;
pub mod library;
pub mod log;
pub mod meta;
pub mod module;
pub mod modules;
pub mod naming;
pub mod notify;
pub mod perm;
pub mod prowlarr;
pub mod real;
pub mod scan;
pub mod state;
pub mod subs;
pub mod thumbs;
pub mod tls;
pub mod trickplay;
pub mod watch;
pub mod web;

pub use redb;

#[cfg(test)]
mod tests {
    #[test]
    fn the_app_from_this_tree_speaks_this_servers_api() {
        use nocturne_core::server_client::{API_MAX, API_MIN};
        assert!((API_MIN..=API_MAX).contains(&super::API_VERSION));
    }
}
