//! Ownership of published outputs is scoped to the destination (or explicit `cache_scope`).
//! A single build cache can serve many output directories, including packs without a public
//! asset manifest.

use std::collections::BTreeSet;
use std::fs;
use std::hash::Hash;
use std::io;
use std::path::Path;

use nativeview_hash::{Xxh64Hasher, const_id};
use nativeview_web_delivery::manifest::{AssetManifest, AssetRecord};
use serde::{Deserialize, Serialize};

use super::bundle_scope_key;
use crate::cache::{BuildCache, read_regular, write_if_changed};
use crate::hosting::manifest_asset_records;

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
    assets_subdir: &str,
    cache_scope: Option<&str>,
    manifest: &AssetManifest,
) -> io::Result<()> {
    let dir = dir.canonicalize()?;
    let key = bundle_scope_key("split-outputs", &dir, assets_subdir, cache_scope, "")?;
    let inventory = cache
        .root()
        .join("split-outputs")
        .join(format!("{key}.json"));
    let old = read_regular(&inventory)
        .and_then(|raw| serde_json::from_slice::<Inventory>(&raw).ok())
        .filter(|old| checksum(&key, &old.files) == old.checksum)
        .map(|old| old.files)
        .unwrap_or_default();

    let mut current = BTreeSet::new();
    {
        let maps = manifest.assets.iter().filter_map(|(key, record)| {
            (key.ends_with(".wasm.map") && record.path.ends_with(".wasm.map")).then_some(record)
        });
        for record in manifest
            .code_records()
            .map(|(_, record)| record)
            .chain(manifest.wasm_chunks.values())
            .chain(maps)
        {
            remember(&mut current, record);
        }
        for dict in &manifest.dictionaries {
            remember_path(&mut current, &dict.dcb_path);
        }
    }

    // Protect every file currently referenced anywhere in `manifest`, including `.br`/`.gz`
    // sidecars iff that record actually carries them (so disabling `precompress` still prunes
    // stale sidecars while assets moved into `chunks`, `assets`, etc. keep their live sidecars).
    let mut live = BTreeSet::new();
    for record in manifest_asset_records(manifest) {
        remember(&mut live, record);
    }
    for dict in &manifest.dictionaries {
        remember_path(&mut live, &dict.dcb_path);
    }
    for img in manifest.images.values() {
        remember_path(&mut live, &img.fallback_path);
        for variant in &img.variants {
            remember_path(&mut live, &variant.path);
        }
    }

    for file in old.difference(&current) {
        if !is_output(file) || live.contains(file) {
            continue;
        }
        let path = dir.join(file);
        if !fs::symlink_metadata(&path).is_ok_and(|m| !m.is_dir()) {
            continue;
        }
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
    if let Some(name) = filename(&record.path) {
        names.insert(name.to_owned());
        if record.br_bytes.is_some() {
            names.insert(format!("{name}.br"));
        }
        if record.gz_bytes.is_some() {
            names.insert(format!("{name}.gz"));
        }
    }
}

fn remember_path(names: &mut BTreeSet<String>, path: &str) {
    if let Some(name) = filename(path) {
        names.insert(name.to_owned());
    }
}

fn filename(path: &str) -> Option<&str> {
    path.rsplit('/').next().filter(|name| !name.is_empty())
}

fn is_hex12(s: &str) -> bool {
    s.len() == 12 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

fn is_output(file: &str) -> bool {
    if file.contains(['/', '\\', ':', '\0']) {
        return false;
    }
    if let Some(without_ext) = file.strip_suffix(".dcb") {
        return without_ext
            .rsplit_once('.')
            .and_then(|(rest, dict_hash)| {
                is_hex12(dict_hash).then(|| rest.rsplit_once('.')).flatten()
            })
            .is_some_and(|(stem, wasm_hash)| !stem.is_empty() && is_hex12(wasm_hash));
    }
    let base = file
        .strip_suffix(".br")
        .or_else(|| file.strip_suffix(".gz"))
        .unwrap_or(file);
    [".wasm", ".js", ".wasm.map"].iter().any(|extension| {
        base.strip_suffix(extension)
            .and_then(|stem| stem.rsplit_once('.'))
            .is_some_and(|(stem, hash)| !stem.is_empty() && is_hex12(hash))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_web_delivery::font::{FontAssetRecord, FontDelivery};
    use nativeview_web_delivery::manifest::{DictionaryRecord, JsFallbackAssets};

    fn make_record(name: &str, compressed: bool) -> AssetRecord {
        AssetRecord {
            path: format!("assets/{name}"),
            hash: "012345abcdef".to_owned(),
            raw_bytes: 16,
            gz_bytes: compressed.then_some(10),
            br_bytes: compressed.then_some(8),
            integrity: None,
        }
    }

    fn write_with_sidecars(dir: &Path, name: &str) {
        fs::write(dir.join(name), b"raw").expect("raw");
        fs::write(dir.join(format!("{name}.br")), b"br").expect("br");
        fs::write(dir.join(format!("{name}.gz")), b"gz").expect("gz");
    }

    #[test]
    fn only_a_single_hashed_asset_filename_can_be_pruned() {
        for name in [
            "chunk_abc.012345abcdef.wasm",
            "loader.012345abcdef.js.br",
            "shared_11112222.012345abcdef.wasm.map.gz",
            "app.012345abcdef.fedcba987654.dcb",
            "my.app.012345abcdef.fedcba987654.dcb",
        ] {
            assert!(is_output(name), "expected {name} to be recognized");
            for prefix in ["../", "..\\", "/outside/", "C:", "nested/"] {
                assert!(!is_output(&format!("{prefix}{name}")));
            }
        }
        for other in [
            "unrelated.wasm",
            "app.012345abcdef.txt",
            "app.01234.wasm",
            "assets.manifest.json",
            "app.012345abcdef.dcb",
            ".012345abcdef.fedcba987654.dcb",
            "app.012345abcdef.fedcba987654.dcb.br",
            "app.012345abcdef.fedcba987654.dcb.gz",
            "app.012345abcdef.short.dcb",
        ] {
            assert!(!is_output(other), "expected {other} to be rejected");
        }
    }

    #[test]
    fn live_sidecars_are_protected_across_all_manifest_sections_and_pruned_when_uncompressed() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let assets = tmp.path().join("assets");
        fs::create_dir_all(&assets).expect("assets");
        let cache = BuildCache::new(tmp.path().join("cache"));

        let fallback_name = "shim.012345abcdef.js";
        let font_name = "font.012345abcdef.js";
        let extra_name = "extra.012345abcdef.wasm";
        let dcb_name = "app.012345abcdef.fedcba987654.dcb";
        for name in ["entry.012345abcdef.js", fallback_name, font_name, extra_name] {
            write_with_sidecars(&assets, name);
        }
        fs::write(assets.join(dcb_name), b"dcb").expect("dcb");

        // Build 1 owns all of them as entry/chunks/wasm/dictionaries with precompression.
        let mut m1 = AssetManifest::new(make_record("entry.012345abcdef.js", true));
        m1.chunks = vec![
            make_record(fallback_name, true),
            make_record(font_name, true),
        ];
        m1.wasm = Some(make_record(extra_name, true));
        m1.dictionaries.push(DictionaryRecord {
            dict_sha256: "f".repeat(64),
            dcb_path: format!("assets/{dcb_name}"),
            dcb_bytes: 3,
        });
        reconcile(&cache, &assets, "assets", None, &m1).expect("reconcile 1");

        // Build 2 moves them to js_fallback, external_font_assets, and manifest.assets:
        // - fallback & font stay compressed -> raw + .br + .gz MUST survive.
        // - extra turns uncompressed -> raw survives while stale .br + .gz MUST be pruned.
        // - dcb stays in manifest.dictionaries -> MUST survive.
        let mut m2 = AssetManifest::new(make_record("entry.012345abcdef.js", true));
        m2.js_fallback = Some(JsFallbackAssets {
            shim: make_record(fallback_name, true),
            app: make_record("fb_app.012345abcdef.js", true),
            shared: None,
            chunks: Default::default(),
        });
        m2.fonts.push(FontAssetRecord {
            family: "Test".to_owned(),
            weight: "400".to_owned(),
            style: "normal".to_owned(),
            display: nativeview_web_delivery::font::FontDisplay::Swap,
            mime: "font/woff2".to_owned(),
            format: "woff2".to_owned(),
            unicode_range: None,
            critical: false,
            delivery: FontDelivery::External {
                asset: make_record(font_name, true),
            },
        });
        m2.assets
            .insert("vendor/extra.wasm".to_owned(), make_record(extra_name, false));
        m2.dictionaries = m1.dictionaries.clone();
        reconcile(&cache, &assets, "assets", None, &m2).expect("reconcile 2");

        for kept in [
            fallback_name,
            &format!("{fallback_name}.br"),
            &format!("{fallback_name}.gz"),
            font_name,
            &format!("{font_name}.br"),
            &format!("{font_name}.gz"),
            extra_name,
            dcb_name,
        ] {
            assert!(assets.join(kept).is_file(), "expected {kept} to stay live");
        }
        assert!(!assets.join(format!("{extra_name}.br")).exists());
        assert!(!assets.join(format!("{extra_name}.gz")).exists());
    }
}
