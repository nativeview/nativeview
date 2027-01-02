//! Linked modules are fetched only by the consuming component.
#![cfg(feature = "bundle")]
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};
use std::fs;

#[test]
fn linked_modules_are_hashed_siblings_and_never_merged_into_the_entry() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let logical = "snippets/fixture-1324/inline0.js";
    let module = dir.join(logical);
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    let entry = dir.join("app.js");
    fs::write(
        &entry,
        format!(
            r#"
        export function asset() {{ return new URL('{logical}',import.meta.url).href; }}
        export function again() {{ return new URL('./{logical}',import.meta.url).href; }}
        export const unrelated="snippets/unrelated.js";
    "#
        ),
    )
    .unwrap();
    let mut previous = None;
    for (minify, source) in [
        (false, "globalThis.lazyPayload=1"),
        (true, "globalThis.lazyPayload=2"),
    ] {
        fs::write(&module, source).unwrap();
        let mut opts = PackOptions::dev(dir.join("out"));
        opts.minify_js = minify;
        opts.precompress = true;
        let result = pack_web_bundle(&BundleInput::js_only(entry.clone()), &opts).unwrap();
        let manifest = result.manifest;
        assert_eq!(manifest.assets.len(), 1);
        assert!(manifest.chunks.is_empty());
        let asset = &manifest.assets[logical];
        assert_ne!(previous.as_ref(), Some(&asset.hash));
        previous = Some(asset.hash.clone());
        assert!(asset.path.contains(&asset.hash));
        assert!(asset.br_bytes.is_some());
        assert_eq!(
            fs::read_to_string(opts.out_dir.join(&asset.path)).unwrap(),
            source
        );
        let js = fs::read_to_string(opts.out_dir.join(manifest.entry.path)).unwrap();
        assert!(
            js.contains(&asset.hash) && !js.contains(logical) && !js.contains("lazyPayload"),
            "{js}"
        );
        assert!(js.contains("snippets/unrelated.js"));
    }
}

#[test]
fn missing_or_escaping_linked_module_fails_the_build() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    fs::create_dir(dir.join("snippets")).unwrap();
    fs::write(dir.join("outside.js"), "outside").unwrap();
    for path in ["snippets/missing.js", "snippets/../outside.js"] {
        let entry = dir.join("app.js");
        fs::write(
            &entry,
            format!("export const url=new URL('{path}',import.meta.url);"),
        )
        .unwrap();
        let err = pack_web_bundle(
            &BundleInput::js_only(entry),
            &PackOptions::dev(dir.join("out")),
        )
        .unwrap_err();
        assert!(err.to_string().contains(path), "{err}");
    }
}

#[test]
fn dev_flattening_retains_a_lazy_asset_after_snippet_cleanup() {
    use nativeview_web_pack::js_bundle::{JsBundleOptions, bundle_esm_entry};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    fs::create_dir(dir.join("snippets")).unwrap();
    fs::write(dir.join("snippets/reader.js"), "globalThis.reader=1").unwrap();
    let entry = dir.join("app.js");
    fs::write(
        &entry,
        "export const url=new URL('snippets/reader.js',import.meta.url)",
    )
    .unwrap();
    let result = bundle_esm_entry(&entry, &JsBundleOptions::default()).unwrap();
    fs::remove_dir_all(dir.join("snippets")).unwrap();
    assert!(!result.code.contains("snippets/"));
    let linked = fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .find(|f| f.file_name().to_string_lossy().starts_with("linked."))
        .unwrap();
    assert!(result.code.contains(&*linked.file_name().to_string_lossy()));
    assert_eq!(
        fs::read_to_string(linked.path()).unwrap(),
        "globalThis.reader=1"
    );
}
