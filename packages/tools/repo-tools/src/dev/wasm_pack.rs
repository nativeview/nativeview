//! `nv-repo wasm pack`: packs `wasm-bindgen --target web` output via `nativeview-web-pack`
//! (oxc ESM snippet flattening & minification, function size sorting + `wasm-opt`, `xxh64`
//! per-file hashing, pure-Rust `.br`/`.gz`/`.dcb` compression, step caching, and manifests).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nativeview_web_pack::dictionary::DEFAULT_DICTIONARY_HISTORY_LIMIT;
use nativeview_web_pack::hosting::{HostingAdapter, HostingConfigOptions};
use nativeview_web_pack::publish::{
    BUNDLES_DIR, CollectPolicy, ShellBundleEntries, StageDirGuard, StagedWebBundle,
    collect_old_bundles, copy_regular_tree, publish_staged_bundle,
};
use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};
use serde_json::json;

use crate::util::{Res, fail};

/// Arguments for [`pack`].
#[derive(Debug, Clone)]
pub struct WasmPackArgs {
    pub entry_js: PathBuf,
    pub wasm: Option<PathBuf>,
    pub out_dir: PathBuf,
    pub assets_subdir: String,
    pub dev: bool,
    pub brotli_budget: Option<u64>,
    pub strict_budget: bool,
    pub strict_tools: bool,
    pub cache_dir: Option<PathBuf>,
    pub dict_history_dir: Option<PathBuf>,
    pub dict_history_limit: usize,
    pub adapter: Option<String>,
    pub shell_manifest: Option<PathBuf>,
    /// Optional bundle-local static asset directories copied into `<out>/assets/` before publish.
    pub asset_dirs: Vec<PathBuf>,
    /// When set, packs and stages assets into a fresh temp directory and atomically publishes
    /// `<publish_to>/nv-bundles/<hash>/` + `<publish_to>/manifest.json` via `nativeview_web_pack::publish`.
    pub publish_to: Option<PathBuf>,
}

/// Explicitly reclaims expired owned bundle generations inside `<dir>/nv-bundles/` under the
/// exclusive publish lock.
pub fn collect(dir: &Path, keep_previous: usize, min_age_secs: u64) -> Res<()> {
    let report = collect_old_bundles(
        dir,
        CollectPolicy {
            keep_previous,
            min_age: Duration::from_secs(min_age_secs),
        },
    )
    .or_else(fail)?;
    println!(
        "==> collected {} old bundle generation(s) in {}/{BUNDLES_DIR} (freed {} bytes)",
        report.removed_dirs,
        dir.display(),
        report.freed_bytes
    );
    Ok(())
}

/// Runs `nativeview-web-pack` for repository web bundles (e.g. `hosts/web-shell/build.sh`).
pub fn pack(args: &WasmPackArgs) -> Res<()> {
    let input = match &args.wasm {
        Some(wasm) => BundleInput::single_wasm_bindgen(args.entry_js.clone(), wasm.clone()),
        None => BundleInput::js_only(args.entry_js.clone()),
    };

    let stage_guard = match &args.publish_to {
        Some(publish_dir) => {
            Some(StageDirGuard::create_in(publish_dir, "pack.staging").or_else(fail)?)
        }
        None => None,
    };
    let effective_out_dir = stage_guard
        .as_ref()
        .map(|g| g.path().to_path_buf())
        .unwrap_or_else(|| args.out_dir.clone());

    let mut opts = if args.dev {
        PackOptions::dev(effective_out_dir.clone())
    } else {
        PackOptions::release(effective_out_dir.clone())
    };
    opts.assets_subdir = args.assets_subdir.clone();
    opts.brotli_budget_bytes = args.brotli_budget;
    opts.strict_budget = args.strict_budget;
    opts.wasm_opt.strict_tools = args.strict_tools;
    opts.cache_dir = args.cache_dir.clone();
    if let Some(ref history) = args.dict_history_dir {
        opts.dictionary_history_dir = Some(history.clone());
        opts.dictionary_history_limit = if args.dict_history_limit == 0 {
            DEFAULT_DICTIONARY_HISTORY_LIMIT
        } else {
            args.dict_history_limit
        };
    }
    if let Some(ref adapter_raw) = args.adapter {
        let adapter = HostingAdapter::parse(adapter_raw).or_else(fail)?;
        opts.hosting_adapter = Some(adapter);
        opts.hosting_options = HostingConfigOptions {
            assets_subdir: opts.assets_subdir.clone(),
            enable_dictionaries: opts.dictionary_history_dir.is_some(),
            ..HostingConfigOptions::default()
        };
    }

    let packed = pack_web_bundle(&input, &opts).or_else(|e| fail(e.to_string()))?;

    for warning in &packed.warnings {
        eprintln!("warning: {warning}");
    }
    if let Some(note) = packed.hosting.as_ref().and_then(|h| h.note.as_deref()) {
        eprintln!("info: {note}");
    }
    print!("{}", packed.format_size_table(args.brotli_budget));

    let mut copied_assets = 0usize;
    for src_dir in &args.asset_dirs {
        copied_assets += copy_regular_tree(src_dir, &effective_out_dir.join("assets")).or_else(fail)?;
    }

    if let (Some(publish_dir), Some(guard)) = (&args.publish_to, stage_guard) {
        let wasm_rel = packed
            .manifest
            .wasm
            .as_ref()
            .map(|w| w.path.as_str())
            .unwrap_or("");
        let staged = StagedWebBundle::from_guard(guard).or_else(fail)?;
        let published = publish_staged_bundle(
            staged,
            publish_dir,
            ShellBundleEntries {
                js_rel: &packed.manifest.entry.path,
                wasm_rel,
                assets_rel: (copied_assets > 0).then_some("assets"),
            },
        )
        .or_else(fail)?;
        if copied_assets > 0 {
            println!("==> staged {copied_assets} app asset(s) -> {}/assets", published.display());
        }
        return Ok(());
    }

    if let Some(ref shell_manifest_path) = args.shell_manifest {
        let wasm_path = packed
            .manifest
            .wasm
            .as_ref()
            .map(|w| w.path.as_str())
            .unwrap_or("");
        let bundle_hash = packed
            .manifest
            .wasm
            .as_ref()
            .map(|w| w.hash.as_str())
            .unwrap_or(packed.manifest.entry.hash.as_str());
        let doc = json!({
            "js": packed.manifest.entry.path,
            "wasm": wasm_path,
            "hash": bundle_hash,
        });
        if let Some(parent) = shell_manifest_path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .or_else(|e| fail(format!("failed to create {}: {e}", parent.display())))?;
        }
        let text = format!("{doc}\n");
        fs::write(shell_manifest_path, text).or_else(|e| {
            fail(format!(
                "failed to write {}: {e}",
                shell_manifest_path.display()
            ))
        })?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL_WASM: &[u8] = &[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];

    #[test]
    fn pack_flattens_snippets_emits_sidecars_and_writes_shell_manifest() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let stage = tmp.path().join("stage");
        let out = tmp.path().join("out");
        let cache = tmp.path().join("cache");
        let snippets = stage.join("snippets/nv-test-0001");
        fs::create_dir_all(&snippets).expect("mkdir snippets");

        fs::write(
            snippets.join("inline0.js"),
            "export function greet() { return 'hello'; }\n",
        )
        .expect("write snippet");
        let entry_js = stage.join("nativeview_web_shell.js");
        fs::write(
            &entry_js,
            r#"import { greet } from "./snippets/nv-test-0001/inline0.js";
export default async function init(u) {
  if (!u) u = new URL("nativeview_web_shell_bg.wasm", import.meta.url);
  return { u, msg: greet() };
}
"#,
        )
        .expect("write entry");
        let wasm = stage.join("nativeview_web_shell_bg.wasm");
        fs::write(&wasm, MINIMAL_WASM).expect("write wasm");

        let shell_manifest = out.join("manifest.json");
        let args = WasmPackArgs {
            entry_js,
            wasm: Some(wasm),
            out_dir: out.clone(),
            assets_subdir: "dist".to_owned(),
            dev: false,
            brotli_budget: Some(1024 * 1024),
            strict_budget: true,
            strict_tools: false,
            cache_dir: Some(cache),
            dict_history_dir: None,
            dict_history_limit: DEFAULT_DICTIONARY_HISTORY_LIMIT,
            adapter: None,
            shell_manifest: Some(shell_manifest.clone()),
            asset_dirs: Vec::new(),
            publish_to: None,
        };

        pack(&args).expect("pack succeeds");

        assert!(out.join("assets.manifest.json").is_file());
        assert!(!out.join("dist/snippets").exists());

        let m_raw = fs::read_to_string(&shell_manifest).expect("read manifest.json");
        let m: serde_json::Value = serde_json::from_str(&m_raw).expect("valid json");
        let js_rel = m["js"].as_str().expect("js field");
        let wasm_rel = m["wasm"].as_str().expect("wasm field");
        assert!(js_rel.starts_with("dist/nativeview_web_shell."));
        assert!(wasm_rel.starts_with("dist/nativeview_web_shell."));
        assert!(out.join(js_rel).is_file());
        assert!(out.join(format!("{js_rel}.br")).is_file());
        assert!(out.join(format!("{js_rel}.gz")).is_file());
        assert!(out.join(wasm_rel).is_file());
        assert!(out.join(format!("{wasm_rel}.br")).is_file());
        assert!(out.join(format!("{wasm_rel}.gz")).is_file());

        let js_code = fs::read_to_string(out.join(js_rel)).expect("read packed js");
        assert!(!js_code.contains("./snippets/"));
        assert!(js_code.contains("hello"));
    }

    #[test]
    fn pack_with_publish_to_stages_assets_inside_hash_dir_before_manifest_swap() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let stage = tmp.path().join("stage");
        let assets_src = tmp.path().join("app-assets");
        let publish_dir = tmp.path().join("pkg/kitchen-sink");
        fs::create_dir_all(&stage).expect("stage");
        fs::create_dir_all(assets_src.join("icons")).expect("assets");
        fs::write(assets_src.join("icons/house.svg"), "<svg>home</svg>").expect("icon");

        let entry_js = stage.join("nativeview_web_shell.js");
        fs::write(
            &entry_js,
            "export default async function init(u){if(!u)u=new URL(\"nativeview_web_shell_bg.wasm\",import.meta.url);return u;}\n",
        )
        .expect("entry");
        let wasm = stage.join("nativeview_web_shell_bg.wasm");
        fs::write(&wasm, MINIMAL_WASM).expect("wasm");

        pack(&WasmPackArgs {
            entry_js,
            wasm: Some(wasm),
            out_dir: publish_dir.clone(),
            assets_subdir: "dist".to_owned(),
            dev: true,
            brotli_budget: None,
            strict_budget: false,
            strict_tools: false,
            cache_dir: None,
            dict_history_dir: None,
            dict_history_limit: DEFAULT_DICTIONARY_HISTORY_LIMIT,
            adapter: None,
            shell_manifest: None,
            asset_dirs: vec![assets_src],
            publish_to: Some(publish_dir.clone()),
        })
        .expect("atomic publish pack succeeds");

        let m: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(publish_dir.join("manifest.json")).unwrap())
                .unwrap();
        let hash = m["hash"].as_str().expect("hash");
        let js_rel = m["js"].as_str().expect("js");
        let wasm_rel = m["wasm"].as_str().expect("wasm");
        let assets_rel = m["assets"].as_str().expect("assets");
        assert!(js_rel.starts_with(&format!("{BUNDLES_DIR}/{hash}/dist/")));
        assert!(wasm_rel.starts_with(&format!("{BUNDLES_DIR}/{hash}/dist/")));
        assert_eq!(assets_rel, format!("{BUNDLES_DIR}/{hash}/assets"));
        assert!(publish_dir.join(js_rel).is_file());
        assert!(publish_dir.join(wasm_rel).is_file());
        assert!(publish_dir.join(BUNDLES_DIR).join(hash).join("assets.manifest.json").is_file());
        assert_eq!(
            fs::read_to_string(publish_dir.join(assets_rel).join("icons/house.svg")).unwrap(),
            "<svg>home</svg>"
        );
    }
}
