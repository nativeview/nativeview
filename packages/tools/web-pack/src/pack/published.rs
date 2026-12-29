//! Ownership of published split outputs is scoped to the destination. A single build cache
//! can serve many output directories, including packs without a public asset manifest.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;

use nativeview_hash::{Xxh64Hasher, const_id};
use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord};
use serde::{Deserialize, Serialize};
use std::hash::Hash;

use crate::cache::{BuildCache, read_regular, step_cache_key, write_if_changed};
use crate::hosting::manifest_hashed_asset_paths;

#[derive(Serialize, Deserialize)]
struct Inventory {
    files: BTreeSet<String>,
    checksum: u64,
}

fn checksum(key: &str, files: &BTreeSet<String>) -> u64 {
    let mut hash = Xxh64Hasher::new(const_id("split-outputs"));
    (key, files).hash(&mut hash);
    hash.digest()
}

/// Keep a compact inventory outside the public directory. Never use an old manifest path for
/// deletion. Only immediate, content-named children of the current asset directory are eligible.
pub(super) fn reconcile(
    cache: &BuildCache,
    dir: &Path,
    manifest: &AssetManifest,
) -> io::Result<()> {
    let dir = dir.canonicalize()?;
    let key = step_cache_key("split-outputs", dir.as_os_str().as_encoded_bytes(), "v1");
    let inventory = cache
        .root()
        .join("split-outputs")
        .join(format!("{key}.json"));
    let old = read_regular(&inventory)
        .and_then(|raw| serde_json::from_slice::<Inventory>(&raw).ok())
        .filter(|old| checksum(&key, &old.files) == old.checksum)
        .map(|old| old.files)
        .unwrap_or_default();
    if old.is_empty() && manifest.wasm_chunks.is_empty() {
        return Ok(());
    }

    let mut current = BTreeSet::new();
    {
        let maps = manifest
            .assets
            .iter()
            .filter_map(|(key, record)| key.ends_with(".wasm.map").then_some(record));
        for record in std::iter::once(&manifest.entry)
            .chain(manifest.wasm.iter())
            .chain(manifest.wasm_chunks.values())
            .chain(maps)
        {
            remember(&mut current, record);
        }
    }

    // An asset may still be live when a build stops splitting (or as an extra asset).
    let live: BTreeSet<_> = manifest_hashed_asset_paths(manifest)
        .into_iter()
        .filter_map(|rel| rel.rsplit('/').next())
        .collect();
    for file in old.difference(&current) {
        if !is_output(file) || live.contains(file.as_str()) {
            continue;
        }
        let path = dir.join(file);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    let snapshot = Inventory {
        checksum: checksum(&key, &current),
        files: current,
    };
    write_if_changed(&inventory, &serde_json::to_vec(&snapshot)?)?;
    Ok(())
}

fn remember(names: &mut BTreeSet<String>, record: &AssetRecord) {
    if let Some(name) = record.path.rsplit('/').next() {
        names.insert(name.to_owned());
        if record.br_bytes.is_some() {
            names.insert(format!("{name}.br"));
        }
        if record.gz_bytes.is_some() {
            names.insert(format!("{name}.gz"));
        }
    }
}

fn is_output(file: &str) -> bool {
    if file.contains(['/', '\\', ':', '\0']) {
        return false;
    }
    let base = file
        .strip_suffix(".br")
        .or_else(|| file.strip_suffix(".gz"))
        .unwrap_or(file);
    [".wasm", ".js", ".wasm.map"].iter().any(|extension| {
        base.strip_suffix(extension)
            .and_then(|stem| stem.rsplit_once('.'))
            .is_some_and(|(stem, hash)| {
                !stem.is_empty() && hash.len() == 12 && hash.bytes().all(|c| c.is_ascii_hexdigit())
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_single_hashed_asset_filename_can_be_pruned() {
        for name in [
            "chunk_abc.012345abcdef.wasm",
            "loader.012345abcdef.js.br",
            "shared_11112222.012345abcdef.wasm.map.gz",
        ] {
            assert!(is_output(name));
            for prefix in ["../", "..\\", "/outside/", "C:", "nested/"] {
                assert!(!is_output(&format!("{prefix}{name}")));
            }
        }
        for other in [
            "unrelated.wasm",
            "app.012345abcdef.txt",
            "app.01234.wasm",
            "assets.manifest.json",
        ] {
            assert!(!is_output(other));
        }
    }
}
