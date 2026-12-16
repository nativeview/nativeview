//! `wasm32-unknown-unknown` `wasm-release` build + `wasm-bindgen` + `nativeview-web-pack`
//! pipeline for `examples/nativeview-docs-site`.
//!
//! Produces a single minified, snippet-flattened JS bundle + WAT-sorted / compression-tuned
//! `wasm-opt` WASM binary with independent `xxh64` content hashes under `<out>/assets/`,
//! `.br` (quality 11) + `.gz` (level 9) sidecars, and `<out>/assets.manifest.json`.

use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_web_delivery::manifest::AssetManifest;
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};

/// File stem of the docs-site cdylib and of everything `wasm-bindgen` writes for it
/// (`<stem>.js`, `<stem>_bg.wasm`).
pub(crate) const BUNDLE_STEM: &str = "nativeview_docs_site";

static STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn build_wasm_hydration_bundle(
    repo_root: &Path,
    target_dir: &Path,
    out_dir: &Path,
) -> Result<AssetManifest, String> {
    println!("==> Compiling nativeview-docs-site (wasm32-unknown-unknown, wasm-release)...");
    let out = Command::new("cargo")
        .current_dir(repo_root)
        .env("CARGO_TARGET_DIR", target_dir)
        .args([
            "rustc",
            "--locked",
            "-p",
            "nativeview-docs-site",
            "--lib",
            "--crate-type",
            "cdylib",
            "--no-default-features",
            "--features",
            "web",
            "--target",
            "wasm32-unknown-unknown",
            "--profile",
            "wasm-release",
            "--message-format=json-render-diagnostics",
            "--",
            "-C",
            "link-arg=--emit-relocs",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("failed to invoke cargo for wasm32 build: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo wasm32 build failed with status {}", out.status));
    }

    let wasm_input = parse_cdylib_artifact_from_json(&out.stdout, BUNDLE_STEM, ".wasm")?;
    if !wasm_input.is_file() {
        return Err(format!(
            "expected compiled WASM artifact at {}",
            wasm_input.display()
        ));
    }

    let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let stage_dir = target_dir.join(format!(
        ".nv-docs-bindgen-stage-{}-{seq}",
        std::process::id()
    ));
    if stage_dir.exists() {
        let _ = fs::remove_dir_all(&stage_dir);
    }
    fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("failed to create {}: {e}", stage_dir.display()))?;
    let _guard = TempDirGuard(stage_dir.clone());

    let wasm_bindgen = env::var("WASM_BINDGEN").unwrap_or_else(|_| "wasm-bindgen".to_string());
    println!(
        "==> Running {wasm_bindgen} --target web -> {}",
        stage_dir.display()
    );
    let bg_status = Command::new(&wasm_bindgen)
        .args([
            "--target",
            "web",
            "--no-typescript",
            "--remove-producers-section",
            "--out-dir",
        ])
        .arg(&stage_dir)
        .arg(&wasm_input)
        .status()
        .map_err(|e| {
            format!(
                "failed to run '{wasm_bindgen}' (install with `cargo install wasm-bindgen-cli`): {e}"
            )
        })?;
    if !bg_status.success() {
        return Err(format!("wasm-bindgen failed with status {bg_status}"));
    }

    pack_docs_wasm_from_bindgen_dir(&stage_dir, out_dir)
}

/// Stable cache-invalidation stamp string capturing the hashed JS/WASM paths and SRI digests.
pub(crate) fn wasm_manifest_stamp(manifest: &AssetManifest) -> String {
    format!(
        "{}|{}|{}|{}",
        manifest.entry.path,
        manifest.entry.integrity.as_deref().unwrap_or(""),
        manifest.wasm.as_ref().map_or("", |w| w.path.as_str()),
        manifest
            .wasm
            .as_ref()
            .and_then(|w| w.integrity.as_deref())
            .unwrap_or(""),
    )
}

/// Packs staged `wasm-bindgen` output in `bindgen_dir` into `out_dir` using `nativeview-web-pack`,
/// pruning any stale unhashed or previously hashed docs-site WASM/JS files and `snippets/`.
pub(crate) fn pack_docs_wasm_from_bindgen_dir(
    bindgen_dir: &Path,
    out_dir: &Path,
) -> Result<AssetManifest, String> {
    let raw_js = bindgen_dir.join(format!("{BUNDLE_STEM}.js"));
    let raw_wasm = bindgen_dir.join(format!("{BUNDLE_STEM}_bg.wasm"));
    if !raw_js.is_file() {
        return Err(format!(
            "wasm-bindgen did not emit expected JS glue at {}",
            raw_js.display()
        ));
    }
    if !raw_wasm.is_file() {
        return Err(format!(
            "wasm-bindgen did not emit expected WASM binary at {}",
            raw_wasm.display()
        ));
    }

    println!("==> Packing docs-site web bundle via nativeview-web-pack...");
    let input = BundleInput::single_wasm_bindgen(raw_js, raw_wasm);
    let opts = PackOptions::release(out_dir.to_path_buf());
    let packed = pack_web_bundle(&input, &opts).map_err(|e| format!("web-pack failed: {e}"))?;

    // Prune stale assets only AFTER packing succeeds so a pack failure never wipes existing files.
    let assets_dir = out_dir.join("assets");
    clean_stale_docs_wasm_assets(&assets_dir, &packed.manifest)?;

    for warning in &packed.warnings {
        eprintln!("  [warn] {warning}");
    }
    for line in packed.format_size_table(None).lines() {
        println!("  {line}");
    }

    Ok(packed.manifest)
}

fn clean_stale_docs_wasm_assets(
    assets_dir: &Path,
    manifest: &AssetManifest,
) -> Result<(), String> {
    if !assets_dir.is_dir() {
        return Ok(());
    }
    let mut keep_names: HashSet<String> = HashSet::new();
    for (_, rec) in manifest.code_records() {
        if let Some(name) = Path::new(&rec.path).file_name().and_then(|n| n.to_str()) {
            keep_names.insert(name.to_owned());
            keep_names.insert(format!("{name}.br"));
            keep_names.insert(format!("{name}.gz"));
        }
    }
    for rec in manifest.assets.values() {
        if let Some(name) = Path::new(&rec.path).file_name().and_then(|n| n.to_str()) {
            keep_names.insert(name.to_owned());
            keep_names.insert(format!("{name}.br"));
            keep_names.insert(format!("{name}.gz"));
        }
    }
    for dict in &manifest.dictionaries {
        if let Some(name) = Path::new(&dict.dcb_path).file_name().and_then(|n| n.to_str()) {
            keep_names.insert(name.to_owned());
        }
    }

    let snippets = assets_dir.join("snippets");
    if snippets.exists() {
        fs::remove_dir_all(&snippets)
            .map_err(|e| format!("failed to remove stale {}: {e}", snippets.display()))?;
    }
    let entries = fs::read_dir(assets_dir)
        .map_err(|e| format!("failed to read {}: {e}", assets_dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate {}: {e}", assets_dir.display()))?;
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if !name_str.starts_with(BUNDLE_STEM) || keep_names.contains(name_str) {
            continue;
        }
        let is_bundle_file = name_str.ends_with(".js")
            || name_str.ends_with(".js.br")
            || name_str.ends_with(".js.gz")
            || name_str.ends_with(".wasm")
            || name_str.ends_with(".wasm.br")
            || name_str.ends_with(".wasm.gz")
            || name_str.ends_with(".dcb");
        if is_bundle_file && entry.path().is_file() {
            fs::remove_file(entry.path())
                .map_err(|e| format!("failed to remove stale {}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

fn parse_cdylib_artifact_from_json(
    stdout: &[u8],
    lib_name: &str,
    suffix: &str,
) -> Result<PathBuf, String> {
    let normalized = lib_name.replace('-', "_");
    let mut found: Option<PathBuf> = None;
    for line in stdout.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        if msg.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact") {
            continue;
        }
        let matches_target = msg
            .pointer("/target/name")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|n| n.replace('-', "_") == normalized);
        if !matches_target {
            continue;
        }
        let is_cdylib = msg
            .pointer("/target/crate_types")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("cdylib")))
            || msg
                .pointer("/target/kind")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|a| a.iter().any(|v| v.as_str() == Some("cdylib")));
        if !is_cdylib {
            continue;
        }
        if let Some(files) = msg.get("filenames").and_then(serde_json::Value::as_array) {
            for f in files.iter().filter_map(serde_json::Value::as_str) {
                if f.ends_with(suffix) {
                    found = Some(PathBuf::from(f));
                }
            }
        }
    }
    found.ok_or_else(|| {
        format!("cargo JSON output contained no `cdylib` artifact ending with '{suffix}' for '{lib_name}'")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_cdylib_artifact_from_json_handles_custom_target_and_windows_import_libs() {
        let json = br#"
{"reason":"compiler-artifact","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"nativeview_studio_workspace"},"filenames":["/t/aarch64-apple-darwin/debug/libnativeview_studio_workspace.dylib"]}
{"reason":"compiler-artifact","target":{"kind":["cdylib"],"crate_types":["cdylib"],"name":"nativeview_example_kitchen_sink"},"filenames":["C:\\t\\x86_64-pc-windows-msvc\\debug\\nativeview_example_kitchen_sink.dll.lib","C:\\t\\x86_64-pc-windows-msvc\\debug\\nativeview_example_kitchen_sink.dll"]}
"#;
        assert_eq!(
            parse_cdylib_artifact_from_json(json, "nativeview-studio-workspace", ".dylib").unwrap(),
            PathBuf::from("/t/aarch64-apple-darwin/debug/libnativeview_studio_workspace.dylib")
        );
        assert_eq!(
            parse_cdylib_artifact_from_json(json, "nativeview_example_kitchen_sink", ".dll").unwrap(),
            PathBuf::from(r"C:\t\x86_64-pc-windows-msvc\debug\nativeview_example_kitchen_sink.dll")
        );
        assert!(parse_cdylib_artifact_from_json(json, "missing", ".dylib").is_err());
    }

    #[test]
    fn pack_docs_wasm_from_bindgen_dir_packs_hashed_bundle_and_prunes_stale() {
        let root = std::env::temp_dir().join(format!(
            "nv_docs_wasm_pack_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let stage = root.join("stage");
        let out = root.join("dist");
        fs::create_dir_all(stage.join("snippets/nv-clipboard-abc")).expect("mkdir snippets");
        fs::create_dir_all(out.join("assets/snippets/old")).expect("mkdir stale");
        fs::write(out.join("assets/nativeview_docs_site.000000000000.js"), "stale").expect("stale js");
        fs::write(out.join("assets/unrelated.svg"), "<svg/>").expect("keep svg");

        fs::write(
            stage.join("snippets/nv-clipboard-abc/inline0.js"),
            "export function copyText(t) { return `copied:${t}`; }\n",
        )
        .expect("snippet");
        fs::write(
            stage.join(format!("{BUNDLE_STEM}.js")),
            format!(
                r#"import {{ copyText }} from "./snippets/nv-clipboard-abc/inline0.js";
export function hydrate_docs_app() {{ return copyText("ok"); }}
export default async function init(p) {{
  if (!p) p = new URL("{BUNDLE_STEM}_bg.wasm", import.meta.url);
  return p;
}}
"#
            ),
        )
        .expect("entry js");
        let minimal_wasm = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        fs::write(stage.join(format!("{BUNDLE_STEM}_bg.wasm")), minimal_wasm).expect("wasm");

        let manifest = pack_docs_wasm_from_bindgen_dir(&stage, &out).expect("pack docs wasm");
        assert!(manifest.entry.path.starts_with(&format!("assets/{BUNDLE_STEM}.")));
        assert!(manifest.entry.path.ends_with(".js"));
        let wasm_rec = manifest.wasm.as_ref().expect("wasm record");
        assert!(wasm_rec.path.starts_with(&format!("assets/{BUNDLE_STEM}.")));
        assert!(wasm_rec.path.ends_with(".wasm"));

        assert!(out.join(&manifest.entry.path).is_file());
        assert!(out.join(format!("{}.br", manifest.entry.path)).is_file());
        assert!(out.join(format!("{}.gz", manifest.entry.path)).is_file());
        assert!(out.join(&wasm_rec.path).is_file());
        assert!(out.join(format!("{}.br", wasm_rec.path)).is_file());
        assert!(out.join(format!("{}.gz", wasm_rec.path)).is_file());
        assert!(out.join("assets.manifest.json").is_file());

        // Stale snippets & old hashed files pruned; unrelated SVGs preserved.
        assert!(!out.join("assets/snippets").exists());
        assert!(!out.join("assets/nativeview_docs_site.000000000000.js").exists());
        assert!(out.join("assets/unrelated.svg").is_file());

        // Pack failure must NOT wipe existing packed assets.
        let prev_entry_path = out.join(&manifest.entry.path);
        fs::write(stage.join(format!("{BUNDLE_STEM}.js")), "export const broken = (;\n")
            .expect("write broken js");
        assert!(
            pack_docs_wasm_from_bindgen_dir(&stage, &out).is_err(),
            "broken JS must fail web-pack"
        );
        assert!(
            prev_entry_path.is_file(),
            "existing packed entry must remain intact when a subsequent pack fails"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn clean_stale_docs_wasm_assets_retains_manifest_dcb_and_prunes_stale_dcb() {
        let root = std::env::temp_dir().join(format!(
            "nv_docs_wasm_dcb_keep_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let assets = root.join("assets");
        fs::create_dir_all(&assets).expect("mkdir");

        let active_dcb = format!("{BUNDLE_STEM}.222222222222.111111111111.dcb");
        let stale_dcb = format!("{BUNDLE_STEM}.000000000000.999999999999.dcb");
        fs::write(assets.join(&active_dcb), b"active-dcb").expect("write active");
        fs::write(assets.join(&stale_dcb), b"stale-dcb").expect("write stale");

        let manifest = AssetManifest {
            schema_version: 1,
            entry: nativeview_web_delivery::manifest::AssetRecord {
                path: format!("assets/{BUNDLE_STEM}.222222222222.js"),
                hash: "222222222222".to_owned(),
                raw_bytes: 10,
                gz_bytes: None,
                br_bytes: None,
                integrity: None,
            },
            chunks: Vec::new(),
            wasm: None,
            assets: std::collections::BTreeMap::new(),
            dictionaries: vec![nativeview_web_delivery::manifest::DictionaryRecord {
                dict_sha256: "a".repeat(64),
                dcb_path: format!("assets/{active_dcb}"),
                dcb_bytes: 10,
            }],
            fonts: Vec::new(),
        };

        clean_stale_docs_wasm_assets(&assets, &manifest).expect("clean stale");
        assert!(assets.join(&active_dcb).is_file(), "active .dcb must be retained");
        assert!(!assets.join(&stale_dcb).exists(), "stale .dcb must be pruned");

        let _ = fs::remove_dir_all(&root);
    }
}
