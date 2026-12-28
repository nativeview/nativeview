//! `wasm32-unknown-unknown` `wasm-release` build + `wasm-bindgen` + `nativeview-web-pack`
//! pipeline for `examples/nativeview-docs-site`.
//!
//! Produces a single minified, snippet-flattened JS bundle + WAT-sorted / compression-tuned
//! `wasm-opt` WASM binary with independent `xxh64` content hashes under `<out>/assets/`,
//! `.br` (quality 11) + `.gz` (level 9) sidecars, and `<out>/assets.manifest.json`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_cargo::artifact::{ArtifactOwner, parse_cdylib_artifact};
use nativeview_web_delivery::manifest::{ASSET_MANIFEST_FILENAME, AssetManifest, JsFallbackAssets};
use nativeview_web_pack::bindgen::{BindgenOptions, Bindings, bindgen_web};
use nativeview_web_pack::html::emit_js_fallback_boot_module;
use nativeview_web_pack::js_codegen::{
    JsCodegenBuildSpec, pack_js_fallback, probe_build_std_support, wasm_build_std_cargo_args,
};
use nativeview_web_pack::manifest_json::encode_asset_manifest;
use nativeview_web_pack::{PackOptions, pack_web_bundle};

use crate::build::BuildOptions;

/// Web hydration compilation engine for `nativeview-docs-site build --web-engine`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DocsWebEngine {
    #[default]
    Wasm,
    Dual,
    Js,
}

impl DocsWebEngine {
    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("wasm") {
            Ok(Self::Wasm)
        } else if trimmed.eq_ignore_ascii_case("dual") {
            Ok(Self::Dual)
        } else if trimmed.eq_ignore_ascii_case("js") {
            Ok(Self::Js)
        } else {
            Err(format!(
                "invalid --web-engine '{trimmed}' (expected one of: wasm, dual, js)"
            ))
        }
    }
}

/// File stem of the docs-site cdylib and of everything `wasm-bindgen` writes for it
/// (`<stem>.js`, `<stem>_bg.wasm`).
pub(crate) const BUNDLE_STEM: &str = "nativeview_docs_site";

/// Comma-separated Cargo feature list for the browser `wasm32` / `rustc-codegen-js` hydration
/// bundle, matching the host SSR binary's `devtools` feature so `/examples/` and
/// `/docs/guides/devtools/` always hydrate with identical tab counts and playground registrations.
/// (`DevToolsSandboxDemo` itself lives in the lazy `pg_devtools` split chunk.)
pub(crate) const fn docs_wasm_features_csv() -> &'static str {
    if cfg!(feature = "devtools") {
        "web,devtools"
    } else {
        "web"
    }
}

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
    opts: &BuildOptions,
) -> Result<AssetManifest, String> {
    let (out_dir, web_engine) = (opts.out.as_path(), opts.web_engine);
    if web_engine == DocsWebEngine::Js {
        let fb = build_docs_js_fallback(repo_root, target_dir, out_dir)?;
        let boot_rec = emit_js_fallback_boot_module(
            out_dir,
            "assets",
            BUNDLE_STEM,
            None,
            &fb,
            true,
            true,
        )
        .map_err(|e| format!("failed to emit docs-site JS-only boot module: {e}"))?;
        let manifest = AssetManifest {
            js_fallback: Some(fb),
            ..AssetManifest::new(boot_rec)
        };
        write_docs_manifest_and_clean(out_dir, &manifest)?;
        return Ok(manifest);
    }

    let wasm_input = match &opts.wasm {
        Some(built) => built.clone(),
        None => compile_docs_wasm(repo_root, target_dir)?,
    };
    if !wasm_input.is_file() {
        return Err(format!(
            "no compiled WASM module at {}",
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

    println!("==> Generating JS/WASM bindings -> {}", stage_dir.display());
    let bindings = bindgen_web(
        &wasm_input,
        &stage_dir,
        &BindgenOptions { remove_producers_section: true, ..Default::default() },
    )?;
    let mut manifest = pack_docs_wasm(&bindings, out_dir, opts.strict_tools)?;
    if web_engine == DocsWebEngine::Dual {
        let fb = build_docs_js_fallback(repo_root, target_dir, out_dir)?;
        let wasm_entry_file = manifest
            .entry
            .path
            .rsplit('/')
            .next()
            .unwrap_or(&manifest.entry.path)
            .to_owned();
        let boot_rec = emit_js_fallback_boot_module(
            out_dir,
            "assets",
            BUNDLE_STEM,
            Some(&format!("./{wasm_entry_file}")),
            &fb,
            true,
            true,
        )
        .map_err(|e| format!("failed to emit docs-site dual-boot module: {e}"))?;
        let prev_entry = std::mem::replace(&mut manifest.entry, boot_rec);
        manifest.chunks.insert(0, prev_entry);
        manifest.js_fallback = Some(fb);
        write_docs_manifest_and_clean(out_dir, &manifest)?;
    }
    Ok(manifest)
}

/// Whether size-optimized `std` (`optimize_for_size`) is enabled for docs-site builds
/// (default `true`; opt out with `NV_DOCS_OPTIMIZE_STD=0`).
pub(crate) fn docs_optimize_std_enabled() -> bool {
    std::env::var("NV_DOCS_OPTIMIZE_STD")
        .ok()
        .is_none_or(|v| !matches!(v.trim(), "0" | "false" | "off" | "no"))
}

/// Cargo arguments for compiling the docs-site `wasm32` hydration bundle, appending
/// `-Zbuild-std=std,panic_abort -Zbuild-std-features=optimize_for_size` when supported.
pub(crate) fn docs_wasm_cargo_args(use_build_std: bool) -> Vec<String> {
    if !use_build_std {
        return vec!["docs-wasm".to_owned()];
    }
    let mut args: Vec<String> = [
        "rustc", "--locked", "--package", "nativeview-docs-site", "--lib", "--crate-type",
        "cdylib", "--no-default-features", "--features", docs_wasm_features_csv(),
        "--target", "wasm32-unknown-unknown", "--profile", "wasm-release",
        "--message-format", "json-render-diagnostics",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.extend(wasm_build_std_cargo_args().into_iter().map(str::to_owned));
    args.extend(["--", "-C", "link-arg=--emit-relocs"].into_iter().map(str::to_owned));
    args
}

fn docs_build_std_support(repo_root: &Path) -> nativeview_web_pack::js_codegen::BuildStdSupport {
    if docs_optimize_std_enabled() {
        return probe_build_std_support(repo_root);
    }
    nativeview_web_pack::js_codegen::BuildStdSupport {
        supported: false,
        reason: Some("disabled via NV_DOCS_OPTIMIZE_STD".to_owned()),
    }
}

/// Compiles the docs-site `wasm32` module using size-optimized `-Zbuild-std` when available,
/// falling back cleanly to the `docs-wasm` alias of `.cargo/config.toml`.
fn compile_docs_wasm(repo_root: &Path, target_dir: &Path) -> Result<PathBuf, String> {
    let support = docs_build_std_support(repo_root);
    let note = if support.supported {
        "-Zbuild-std optimize_for_size".to_owned()
    } else {
        format!("prebuilt std: {}", support.reason.as_deref().unwrap_or("fallback"))
    };
    println!("==> Compiling nativeview-docs-site (wasm32-unknown-unknown, wasm-release, {note})...");
    let out = Command::new("cargo")
        .current_dir(repo_root)
        .env("CARGO_TARGET_DIR", target_dir)
        .args(docs_wasm_cargo_args(support.supported))
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("failed to invoke cargo for wasm32 build: {e}"))?;
    if !out.status.success() {
        return Err(format!("cargo wasm32 build failed with status {}", out.status));
    }
    parse_cdylib_artifact(&out.stdout, ArtifactOwner::Name(BUNDLE_STEM), ".wasm")
}

fn build_docs_js_fallback(
    repo_root: &Path,
    target_dir: &Path,
    out_dir: &Path,
) -> Result<JsFallbackAssets, String> {
    let support = docs_build_std_support(repo_root);
    let optimize_std = support.supported;
    let note = if optimize_std {
        ", optimize_for_size std".to_owned()
    } else {
        format!(", standard std ({})", support.reason.as_deref().unwrap_or("fallback"))
    };
    println!("==> Compiling nativeview-docs-site zero-WASM JS fallback (rustc-codegen-js{note})...");
    let spec = JsCodegenBuildSpec {
        manifest_path: repo_root.join("Cargo.toml"),
        package: Some("nativeview-docs-site".to_owned()),
        lib: true,
        crate_type_override: Some("cdylib".to_owned()),
        locked: true,
        lib_stem: BUNDLE_STEM.to_owned(),
        profile: "wasm-release".to_owned(),
        features: docs_wasm_features_csv().split(',').map(str::to_owned).collect(),
        no_default_features: true,
        extra_cargo_args: Vec::new(),
        target_dir: target_dir.to_path_buf(),
        out_dir: out_dir.to_path_buf(),
        assets_subdir: "assets".to_owned(),
        release: true,
        optimize_std,
        precompress: true,
        emit_sri: true,
        cache_dir: Some(target_dir.join("nv-web-cache")),
        split_prefix: Some(nativeview_view::SPLIT_SYMBOL_PREFIX.to_owned()),
    };
    pack_js_fallback(&spec).map_err(|e| format!("docs-site js-codegen fallback failed: {e}"))
}

fn write_docs_manifest_and_clean(out_dir: &Path, manifest: &AssetManifest) -> Result<(), String> {
    let manifest_path = out_dir.join(ASSET_MANIFEST_FILENAME);
    let json = encode_asset_manifest(manifest)
        .map_err(|e| format!("failed to serialize {ASSET_MANIFEST_FILENAME}: {e}"))?;
    fs::write(&manifest_path, json)
        .map_err(|e| format!("failed to write {}: {e}", manifest_path.display()))?;
    clean_stale_docs_wasm_assets(&out_dir.join("assets"), manifest)?;
    for line in manifest.format_size_table(None).lines() {
        println!("  {line}");
    }
    Ok(())
}

/// Stable cache-invalidation stamp string capturing the hashed JS/WASM + fallback paths and SRI digests.
pub(crate) fn wasm_manifest_stamp(manifest: &AssetManifest) -> String {
    let (shim_p, shim_i, app_p, app_i) = match &manifest.js_fallback {
        Some(fb) => (
            fb.shim.path.as_str(),
            fb.shim.integrity.as_deref().unwrap_or(""),
            fb.app.path.as_str(),
            fb.app.integrity.as_deref().unwrap_or(""),
        ),
        None => ("", "", "", ""),
    };
    let mut out = format!(
        "{}|{}|{}|{}|{}|{}|{}|{}",
        manifest.entry.path,
        manifest.entry.integrity.as_deref().unwrap_or(""),
        manifest.wasm.as_ref().map_or("", |w| w.path.as_str()),
        manifest
            .wasm
            .as_ref()
            .and_then(|w| w.integrity.as_deref())
            .unwrap_or(""),
        shim_p,
        shim_i,
        app_p,
        app_i,
    );
    for chunk in &manifest.chunks {
        out.push('|');
        out.push_str(&chunk.path);
    }
    for (id, rec) in &manifest.wasm_chunks {
        out.push('|');
        out.push_str(id);
        out.push('=');
        out.push_str(&rec.path);
    }
    if let Some(fb) = &manifest.js_fallback {
        if let Some(shared) = &fb.shared {
            out.push_str("|shared=");
            out.push_str(&shared.path);
        }
        for (id, rec) in &fb.chunks {
            out.push_str("|js:");
            out.push_str(id);
            out.push('=');
            out.push_str(&rec.path);
        }
    }
    out
}

/// Packs the generated glue pair into `out_dir` using `nativeview-web-pack`, pruning any stale unhashed or previously hashed docs-site WASM/JS files and `snippets/`.
pub(crate) fn pack_docs_wasm(
    bindings: &Bindings,
    out_dir: &Path,
    strict_tools: bool,
) -> Result<AssetManifest, String> {
    println!("==> Packing docs-site web bundle via nativeview-web-pack...");
    let input = bindings.bundle_input();
    let mut opts = PackOptions::release(out_dir.to_path_buf());
    opts.wasm_opt.strict_tools = strict_tools;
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
    for rec in manifest.wasm_chunks.values() {
        if let Some(name) = Path::new(&rec.path).file_name().and_then(|n| n.to_str()) {
            keep_names.insert(name.to_owned());
            keep_names.insert(format!("{name}.br"));
            keep_names.insert(format!("{name}.gz"));
        }
    }
    if let Some(fb) = &manifest.js_fallback {
        for rec in fb.all_records() {
            if let Some(name) = Path::new(&rec.path).file_name().and_then(|n| n.to_str()) {
                keep_names.insert(name.to_owned());
                keep_names.insert(format!("{name}.br"));
                keep_names.insert(format!("{name}.gz"));
            }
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
        let owned_prefix = name_str.starts_with(BUNDLE_STEM)
            || name_str.starts_with("shim.")
            || name_str.starts_with("shared.")
            || name_str.starts_with(nativeview_view::SPLIT_CHUNK_FILE_PREFIX);
        if !owned_prefix || keep_names.contains(name_str) {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The glue pair `bindgen_web` writes into `dir`.
    fn glue(dir: &Path) -> Bindings {
        Bindings {
            entry_js: dir.join(format!("{BUNDLE_STEM}.js")),
            wasm: dir.join(format!("{BUNDLE_STEM}_bg.wasm")),
        }
    }

    #[test]
    fn pack_docs_wasm_packs_hashed_bundle_and_prunes_stale() {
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

        let manifest = pack_docs_wasm(&glue(&stage), &out, false).expect("pack docs wasm");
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
            pack_docs_wasm(&glue(&stage), &out, false).is_err(),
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
            dictionaries: vec![nativeview_web_delivery::manifest::DictionaryRecord {
                dict_sha256: "a".repeat(64),
                dcb_path: format!("assets/{active_dcb}"),
                dcb_bytes: 10,
            }],
            ..AssetManifest::new(nativeview_web_delivery::manifest::AssetRecord {
                path: format!("assets/{BUNDLE_STEM}.222222222222.js"),
                hash: "222222222222".to_owned(),
                raw_bytes: 10,
                gz_bytes: None,
                br_bytes: None,
                integrity: None,
            })
        };

        clean_stale_docs_wasm_assets(&assets, &manifest).expect("clean stale");
        assert!(assets.join(&active_dcb).is_file(), "active .dcb must be retained");
        assert!(!assets.join(&stale_dcb).exists(), "stale .dcb must be pruned");

        // Also verify js_fallback shim + app + shared + chunks are retained and stamped while stale files are pruned.
        let active_shim = "shim.aaaaaaaaaaaa.js";
        let stale_shim = "shim.000000000000.js";
        let active_fb = format!("{BUNDLE_STEM}.fallback.bbbbbbbbbbbb.js");
        let active_shared = "shared.cccccccccccc.js";
        let stale_shared = "shared.000000000000.js";
        let active_chunk = "chunk_docs_landing.dddddddddddd.js";
        let stale_chunk = "chunk_docs_landing.000000000000.js";
        fs::write(assets.join(active_shim), b"shim").expect("write active shim");
        fs::write(assets.join(stale_shim), b"stale").expect("write stale shim");
        fs::write(assets.join(&active_fb), b"app").expect("write active fb");
        fs::write(assets.join(active_shared), b"shared").expect("write active shared");
        fs::write(assets.join(stale_shared), b"stale").expect("write stale shared");
        fs::write(assets.join(active_chunk), b"chunk").expect("write active chunk");
        fs::write(assets.join(stale_chunk), b"stale").expect("write stale chunk");
        let mut js_chunks = std::collections::BTreeMap::new();
        js_chunks.insert(
            "docs_landing".to_owned(),
            nativeview_web_delivery::manifest::AssetRecord {
                path: format!("assets/{active_chunk}"),
                hash: "dddddddddddd".to_owned(),
                raw_bytes: 5,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-chunk".to_owned()),
            },
        );
        let mut dual = manifest;
        dual.js_fallback = Some(JsFallbackAssets {
            shim: nativeview_web_delivery::manifest::AssetRecord {
                path: format!("assets/{active_shim}"),
                hash: "aaaaaaaaaaaa".to_owned(),
                raw_bytes: 4,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-shim".to_owned()),
            },
            app: nativeview_web_delivery::manifest::AssetRecord {
                path: format!("assets/{active_fb}"),
                hash: "bbbbbbbbbbbb".to_owned(),
                raw_bytes: 3,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-fb".to_owned()),
            },
            shared: Some(nativeview_web_delivery::manifest::AssetRecord {
                path: format!("assets/{active_shared}"),
                hash: "cccccccccccc".to_owned(),
                raw_bytes: 6,
                gz_bytes: None,
                br_bytes: None,
                integrity: Some("sha384-shared".to_owned()),
            }),
            chunks: js_chunks,
        });
        clean_stale_docs_wasm_assets(&assets, &dual).expect("clean dual");
        assert!(assets.join(active_shim).is_file());
        assert!(assets.join(&active_fb).is_file());
        assert!(assets.join(active_shared).is_file());
        assert!(assets.join(active_chunk).is_file());
        assert!(!assets.join(stale_shim).exists());
        assert!(!assets.join(stale_shared).exists());
        assert!(!assets.join(stale_chunk).exists());
        let stamp = wasm_manifest_stamp(&dual);
        assert!(
            stamp.contains("sha384-shim")
                && stamp.contains("sha384-fb")
                && stamp.contains(active_shared)
                && stamp.contains(active_chunk),
            "stamp={stamp}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn docs_wasm_features_mirror_host_ssr_devtools_feature() {
        let features: Vec<&str> = docs_wasm_features_csv().split(',').collect();
        assert!(features.contains(&"web"), "browser bundle must enable web: {features:?}");
        assert_eq!(
            features.contains(&"devtools"),
            cfg!(feature = "devtools"),
            "browser bundle devtools feature must match host SSR binary to prevent hydration mismatches"
        );
        // The alias that compiles the bundle, here and in the docs workflow.
        let config = include_str!("../../../../../.cargo/config.toml");
        let alias = config.split_once("docs-wasm = [").expect("docs-wasm alias").1;
        let alias = alias.split_once("]\n").map_or(alias, |(alias, _)| alias);
        assert!(alias.contains(&format!("\"--features\", \"{}\"", docs_wasm_features_csv())), "{alias}");

        assert_eq!(docs_wasm_cargo_args(false), vec!["docs-wasm".to_owned()]);
        let opt_args = docs_wasm_cargo_args(true);
        assert!(opt_args.contains(&"-Zbuild-std=std,panic_abort".to_owned()), "{opt_args:?}");
        assert!(
            opt_args.contains(&"-Zbuild-std-features=optimize_for_size".to_owned()),
            "{opt_args:?}"
        );
        assert!(opt_args.contains(&docs_wasm_features_csv().to_owned()), "{opt_args:?}");
    }
}
