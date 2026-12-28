//! Runs a real app on the JavaScript engine: `examples/embed-card`, packed the way
//! `nv build -t web --web-engine js` packs it, in Chrome without WebAssembly.
//!
//! The compiler's own suites run small programs under node. What they cannot show is that an app
//! built from the whole engine still starts, takes props, reports events and obeys commands.
#![cfg(test)]

use std::path::Path;
use std::process::Command;

use nativeview_web_pack::js_codegen::{JsCodegenBuildSpec, pack_js_fallback};

#[test]
#[ignore = "compiles embed-card with rustc_codegen_js and needs Chrome; run by `check-all.sh --only web-e2e`"]
fn embed_card_runs_without_webassembly() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("workspace root");
    let target_dir = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), Into::into);
    let out = tempfile::tempdir().expect("temp dir");
    pack_js_fallback(&JsCodegenBuildSpec {
        manifest_path: root.join("Cargo.toml"),
        package: Some("nativeview-embed-card".to_owned()),
        lib: true,
        crate_type_override: Some("cdylib".to_owned()),
        locked: true,
        lib_stem: "embed_card".to_owned(),
        profile: "wasm-release".to_owned(),
        features: vec!["web".to_owned()],
        no_default_features: false,
        extra_cargo_args: Vec::new(),
        target_dir,
        out_dir: out.path().to_path_buf(),
        assets_subdir: "assets".to_owned(),
        release: true,
        optimize_std: true,
        precompress: true,
        emit_sri: false,
        cache_dir: None,
        split_prefix: None,
    })
    .expect("pack embed-card for the JS engine");

    let assets = out.path().join("assets");
    for entry in std::fs::read_dir(&assets).expect("assets").flatten() {
        let size = entry.metadata().expect("asset metadata").len();
        println!("{} {size} B", entry.file_name().to_string_lossy());
    }
    let status = Command::new("node")
        .arg(root.join("examples/embed-card/e2e/js_engine.mjs"))
        .arg(&assets)
        .status()
        .expect("run node");
    assert!(status.success(), "the embed card failed on the JS engine");
}
