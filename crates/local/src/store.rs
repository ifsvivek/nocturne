//! Persistence: the only module allowed to create, rename or remove files, and only the library's own JSON files in
//! its data directory (never anything under a media root; see `tests/readonly.rs`).

use crate::Error;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path};

/// 2: the index leaves out empty fields (`null`, `false`, empty art) and is written as compact JSON. A version 1 file loads as it is; a build that only knows 1 refuses a 2 instead of failing on a missing field.
pub const INDEX_VERSION: u32 = 2;

/// Write `bytes` to `path` via a temp file in the same directory, then rename over the target.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let io = |e| Error::Io(path.to_path_buf(), e);
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(io)?;
    let tmp = dir.join(format!(
        ".{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("data")
    ));
    let mut f = fs::File::create(&tmp).map_err(io)?;
    f.write_all(bytes).map_err(io)?;
    f.sync_all().map_err(io)?;
    fs::rename(&tmp, path).map_err(io)
}

/// Delete files in `dir` whose names are not in `keep` (the library's own downloaded art; never a media path).
pub fn remove_unused(dir: &Path, keep: &std::collections::HashSet<&str>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if !keep.contains(e.file_name().to_string_lossy().as_ref()) {
            let _ = fs::remove_file(e.path());
        }
    }
}

pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<(), Error> {
    write_atomic(path, &serde_json::to_vec_pretty(value)?)
}

/// The index is by far the largest file (one record per media file) and nobody reads it by hand: compact JSON is half the size of the pretty form and loads either.
pub fn save_compact<T: Serialize>(path: &Path, value: &T) -> Result<(), Error> {
    write_atomic(path, &serde_json::to_vec(value)?)
}

/// `index.json`: a current-version file is read straight into the index (no `Value` tree of the whole document in memory), an older one is migrated first. `None` when the file does not exist.
pub fn load_index<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, Error> {
    #[derive(serde::Deserialize)]
    struct Head {
        #[serde(default)]
        version: u32,
    }
    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::Io(path.to_path_buf(), e)),
    };
    if serde_json::from_slice::<Head>(&bytes)?.version == INDEX_VERSION {
        return Ok(Some(serde_json::from_slice(&bytes)?));
    }
    let v = migrate(serde_json::from_slice(&bytes)?)?;
    Ok(Some(serde_json::from_value(v)?))
}

/// `None` when the file does not exist.
pub fn load_value(path: &Path) -> Result<Option<Value>, Error> {
    match fs::read(path) {
        Ok(b) => Ok(Some(serde_json::from_slice(&b)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Io(path.to_path_buf(), e)),
    }
}

pub fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>, Error> {
    load_value(path)?
        .map(|v| serde_json::from_value(v).map_err(Error::from))
        .transpose()
}

/// Bring an index document of any known older version to `INDEX_VERSION`.
/// v0 (the pre-release layout) had only `items`: no version, roots, shows or id counter.
pub fn migrate(mut v: Value) -> Result<Value, Error> {
    let version = v.get("version").and_then(Value::as_u64).unwrap_or(0) as u32;
    if version > INDEX_VERSION {
        return Err(Error::NewerSchema(version));
    }
    if version == 0 {
        let next = v["items"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|i| i["id"].as_u64())
                    .max()
                    .map_or(1, |m| m + 1)
            })
            .unwrap_or(1);
        let o = v
            .as_object_mut()
            .ok_or(Error::Corrupt("index is not an object"))?;
        o.entry("items").or_insert(json!([]));
        o.entry("roots").or_insert(json!([]));
        o.entry("shows").or_insert(json!([]));
        o.insert("next_id".into(), json!(next));
        o.insert("version".into(), json!(1));
    }
    // 1 to 2 changed only how the file is written: every field a version 1 file has is still read.
    v["version"] = json!(INDEX_VERSION);
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrates_v0_to_the_current_version() {
        let old = json!({"items": [{"id": 4}, {"id": 9}]});
        let new = migrate(old).unwrap();
        assert_eq!(new["version"], INDEX_VERSION);
        assert_eq!(new["next_id"], 10);
        assert_eq!(new["roots"], json!([]));
        assert_eq!(new["items"].as_array().unwrap().len(), 2);
        // idempotent
        assert_eq!(migrate(new.clone()).unwrap(), new);
    }

    #[test]
    fn the_index_loads_pretty_compact_and_old() {
        #[derive(serde::Deserialize, PartialEq, Debug)]
        struct Doc {
            version: u32,
            #[serde(default)]
            items: Vec<serde_json::Value>,
        }
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("index.json");
        assert_eq!(load_index::<Doc>(&p).unwrap(), None);
        let doc = json!({"version": INDEX_VERSION, "items": [{"id": 1}, {"id": 2}]});
        save(&p, &doc).unwrap();
        assert_eq!(load_index::<Doc>(&p).unwrap().unwrap().items.len(), 2);
        save_compact(&p, &doc).unwrap();
        assert!(!fs::read_to_string(&p).unwrap().contains('\n'));
        assert_eq!(load_index::<Doc>(&p).unwrap().unwrap().items.len(), 2);
        // A file from before versions existed is migrated on the way in.
        fs::write(&p, r#"{"items": [{"id": 4}]}"#).unwrap();
        assert_eq!(
            load_index::<Doc>(&p).unwrap().unwrap().version,
            INDEX_VERSION
        );
        fs::write(&p, r#"{"version": 1, "items": [{"id": 4}]}"#).unwrap();
        assert_eq!(
            load_index::<Doc>(&p).unwrap().unwrap().version,
            INDEX_VERSION
        );
        fs::write(&p, r#"{"version": 99}"#).unwrap();
        assert!(matches!(load_index::<Doc>(&p), Err(Error::NewerSchema(99))));
    }

    #[test]
    fn refuses_newer_schema() {
        assert!(matches!(
            migrate(json!({"version": 99})),
            Err(Error::NewerSchema(99))
        ));
    }
}
