//! Every route the server registers (core and every module of this build) is in docs/api/openapi.yaml, with the permission it checks (`x-permission`).
use nocturne_core::server::ServerConfig;
use nocturne_server::module::Registry;
use nocturne_server::state::{Paths, Secrets, Shared};
use std::collections::HashMap;

/// `(method, path) -> x-permission` of the document: paths at two spaces, methods at four, keys of an operation at six (the layout the file keeps).
fn documented() -> HashMap<(String, String), Option<String>> {
    let text = std::fs::read_to_string(format!(
        "{}/../../docs/api/openapi.yaml",
        std::env::var("CARGO_MANIFEST_DIR").unwrap()
    ))
    .unwrap();
    let mut out = HashMap::new();
    let mut path = None;
    let mut op: Option<(String, String)> = None;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix("  /").and_then(|l| l.strip_suffix(':')) {
            path = Some(format!("/{p}"));
            op = None;
        } else if !line.starts_with("    ") && !line.trim().is_empty() && !line.starts_with("  ") {
            path = None;
            op = None;
        } else if let (Some(p), Some(m)) = (
            &path,
            line.strip_prefix("    ").and_then(|l| l.strip_suffix(':')),
        ) && ["get", "post", "put", "delete", "patch"].contains(&m)
        {
            let k = (m.to_string(), p.clone());
            out.insert(k.clone(), None);
            op = Some(k);
        } else if let (Some(k), Some(v)) = (&op, line.strip_prefix("      x-permission: ")) {
            out.insert(k.clone(), Some(v.trim().to_string()));
        }
    }
    out
}

#[test]
fn every_registered_route_is_documented_with_its_permission() {
    let d = tempfile::tempdir().unwrap();
    let sh = Shared::new(
        Paths::under(d.path()),
        ServerConfig::default(),
        Secrets::memory(),
        Registry::new(nocturne_server::modules::all()),
    )
    .unwrap();
    let (_, routes) = nocturne_server::api::build(&sh);
    let doc = documented();
    assert!(doc.len() > 20, "the parser found the paths");
    let wrong: Vec<String> = routes
        .iter()
        .filter_map(|(m, p, need)| {
            let want = need.label();
            match doc.get(&(m.to_string(), p.clone())) {
                None => Some(format!("missing {m} {p} {want}")),
                Some(got) if got.as_deref() != Some(want) => {
                    Some(format!("x-permission {m} {p} {want} (documented {got:?})"))
                }
                _ => None,
            }
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "docs/api/openapi.yaml:\n{}",
        wrong.join("\n")
    );
}
