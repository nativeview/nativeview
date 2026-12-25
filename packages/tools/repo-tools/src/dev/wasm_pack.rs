//! `nv-repo wasm pack`: packs `wasm-bindgen --target web` output via `nativeview-web-pack`
//! (oxc ESM snippet flattening & minification, function size sorting + `wasm-opt`, `xxh64`
//! per-file hashing, pure-Rust `.br`/`.gz`/`.dcb` compression, step caching, and manifests).

use std::fs;
use std::path::PathBuf;

use nativeview_web_pack::dictionary::DEFAULT_DICTIONARY_HISTORY_LIMIT;
use nativeview_web_pack::hosting::{HostingAdapter, HostingConfigOptions};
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
}

/// Runs `nativeview-web-pack` for repository web bundles (e.g. `hosts/web-shell/build.sh`).
pub fn pack(args: &WasmPackArgs) -> Res<()> {
    let input = match &args.wasm {
        Some(wasm) => BundleInput::single_wasm_bindgen(args.entry_js.clone(), wasm.clone()),
        None => BundleInput::js_only(args.entry_js.clone()),
    };

    let mut opts = if args.dev {
        PackOptions::dev(args.out_dir.clone())
    } else {
        PackOptions::release(args.out_dir.clone())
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
}
