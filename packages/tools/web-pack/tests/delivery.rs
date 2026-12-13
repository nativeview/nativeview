//! Integration tests for Phase 3B delivery features in `nativeview-web-pack`:
//! - RFC 8288 `103 Early Hints` `Link` headers
//! - Step-level `xxh64` build cache skipping `wasm-opt` and `brotli` on unchanged `.wasm`
//! - RFC 9842 `.dcb` compression dictionary generation inside `pack_web_bundle`
//! - Hosting adapters (`_headers` / `vercel.json` / `static`)

#![cfg(feature = "bundle")]

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use nativeview_web_pack::dictionary::{decode_dcb, sha256_hex};
use nativeview_web_pack::hosting::{HostingAdapter, HostingConfigOptions};
use nativeview_web_pack::wasm_opt::WasmOptOptions;
use nativeview_web_pack::{BundleInput, ExtraAssetInput, PackOptions, pack_web_bundle};

fn synthetic_wasm(len: usize, seed: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    out.extend_from_slice(&[0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]);
    let mut s = seed;
    while out.len() < len {
        s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        out.push((s >> 56) as u8);
    }
    out
}

fn write_js_entry(dir: &Path) -> std::path::PathBuf {
    let entry = dir.join("app.js");
    fs::write(
        &entry,
        "export default async function init(u){ if(!u) u = new URL('app_bg.wasm', import.meta.url); return u; }\n",
    )
    .expect("write app.js");
    entry
}

#[test]
fn early_hints_link_header_includes_entry_chunks_and_wasm() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let out = tmp.path().join("dist");
    fs::create_dir_all(&src).expect("mkdir");
    let entry = write_js_entry(&src);
    let chunk = src.join("worker.js");
    fs::write(&chunk, "export const w = 1;\n").expect("write chunk");
    let wasm = src.join("app_bg.wasm");
    fs::write(&wasm, synthetic_wasm(256, 7)).expect("write wasm");

    let mut input = BundleInput::single_wasm_bindgen(entry, wasm);
    input.chunks.push(chunk);

    let mut opts = PackOptions::release(out);
    opts.wasm_opt = WasmOptOptions {
        sort_funcs: false,
        run_wasm_opt: false,
        strict_tools: false,
        ..Default::default()
    };
    let packed = pack_web_bundle(&input, &opts).expect("pack");

    let link = packed.manifest.early_hints_link_header("/");
    assert_eq!(
        link,
        format!(
            "</{}>; rel=modulepreload; crossorigin, </{}>; rel=modulepreload; crossorigin, </{}>; rel=preload; as=fetch; crossorigin",
            packed.manifest.entry.path,
            packed.manifest.chunks[0].path,
            packed.manifest.wasm.as_ref().expect("wasm").path,
        )
    );
}

#[cfg(unix)]
#[test]
fn step_cache_skips_wasm_opt_and_brotli_when_wasm_unchanged() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let cache_dir = tmp.path().join("nv-web-cache");
    fs::create_dir_all(&src).expect("mkdir");

    let entry = write_js_entry(&src);
    let wasm = src.join("app_bg.wasm");
    fs::write(&wasm, synthetic_wasm(16 * 1024, 99)).expect("write wasm");
    let css = src.join("styles.css");
    fs::write(&css, "body { color: #111; }\n").expect("write css");

    // Fake `wasm-opt` executable that records every non-`--version` invocation in a counter file.
    let counter_file = tmp.path().join("wasm-opt-invocations.log");
    let fake_opt = tmp.path().join("fake-wasm-opt.sh");
    fs::write(
        &fake_opt,
        format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${{1:-}}" == "--version" ]]; then
  echo "wasm-opt version 999-test"
  exit 0
fi
echo run >> "{}"
out=""
src=""
prev=""
for arg in "$@"; do
  if [[ "$prev" == "-o" ]]; then
    out="$arg"
  elif [[ "$arg" != -* ]]; then
    src="$arg"
  fi
  prev="$arg"
done
cp "$src" "$out"
"#,
            counter_file.display()
        ),
    )
    .expect("write fake wasm-opt");
    fs::set_permissions(&fake_opt, fs::Permissions::from_mode(0o755)).expect("chmod");

    let make_opts = |out_dir: std::path::PathBuf| {
        let mut opts = PackOptions::release(out_dir);
        opts.cache_dir = Some(cache_dir.clone());
        opts.wasm_opt = WasmOptOptions {
            sort_funcs: false,
            run_wasm_opt: true,
            strict_tools: true,
            wasm_opt_bin: Some(fake_opt.to_string_lossy().into_owned()),
            ..Default::default()
        };
        opts
    };

    let mut input = BundleInput::single_wasm_bindgen(entry, wasm);
    input.extra_assets.push(ExtraAssetInput {
        logical_path: "styles.css".to_owned(),
        source_path: css.clone(),
    });

    // Build 1: cold cache -> runs fake wasm-opt once and populates brotli/gzip caches.
    let first = pack_web_bundle(&input, &make_opts(tmp.path().join("dist1"))).expect("pack 1");
    assert_eq!(first.cache_stats.wasm_opt_misses, 1);
    assert_eq!(first.cache_stats.wasm_opt_hits, 0);
    assert_eq!(first.cache_stats.brotli_misses, 3); // wasm + js + css
    assert_eq!(
        fs::read_to_string(&counter_file).expect("counter").lines().count(),
        1
    );

    // Edit CSS only (simulating editing HTML/CSS/MDX/images while .wasm + .js stay unchanged).
    fs::write(&css, "body { color: #222; background: #fff; }\n").expect("update css");

    // Build 2: wasm-opt is skipped completely (hit=1, script still ran only 1 time total!),
    // and brotli hits for unchanged wasm + js (only edited css misses).
    let second = pack_web_bundle(&input, &make_opts(tmp.path().join("dist2"))).expect("pack 2");
    assert_eq!(second.cache_stats.wasm_opt_hits, 1);
    assert_eq!(second.cache_stats.wasm_opt_misses, 0);
    assert_eq!(second.cache_stats.brotli_hits, 2); // wasm + js
    assert_eq!(second.cache_stats.brotli_misses, 1); // edited css
    assert_eq!(
        fs::read_to_string(&counter_file).expect("counter").lines().count(),
        1,
        "fake wasm-opt must NOT be invoked on a cache hit"
    );
    assert_eq!(
        first.manifest.wasm.as_ref().expect("w1").hash,
        second.manifest.wasm.as_ref().expect("w2").hash,
    );
}

#[test]
fn pack_web_bundle_emits_rfc9842_dcb_and_hosting_headers_end_to_end() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let history = tmp.path().join("dict-history");
    let cache = tmp.path().join("cache");
    fs::create_dir_all(&src).expect("mkdir");

    let entry = write_js_entry(&src);
    let wasm = src.join("app_bg.wasm");
    let v1 = synthetic_wasm(32 * 1024, 0xCAFE_BABE);
    fs::write(&wasm, &v1).expect("write v1");

    let make_opts = |out: std::path::PathBuf, adapter: HostingAdapter| {
        let mut opts = PackOptions::release(out);
        opts.wasm_opt = WasmOptOptions {
            sort_funcs: false,
            run_wasm_opt: false,
            strict_tools: false,
            ..Default::default()
        };
        opts.cache_dir = Some(cache.clone());
        opts.dictionary_history_dir = Some(history.clone());
        opts.hosting_adapter = Some(adapter);
        opts.hosting_options = HostingConfigOptions::default();
        opts
    };

    let input = BundleInput::single_wasm_bindgen(entry, wasm.clone());
    let p1 = pack_web_bundle(&input, &make_opts(tmp.path().join("out1"), HostingAdapter::Cloudflare))
        .expect("pack v1");
    assert!(p1.manifest.dictionaries.is_empty());

    // Build v2 with a small 512-byte edit.
    let mut v2 = v1.clone();
    for (i, b) in v2[8192..8704].iter_mut().enumerate() {
        *b = b.wrapping_add((i as u8).wrapping_mul(13).wrapping_add(1));
    }
    fs::write(&wasm, &v2).expect("write v2");

    let out2 = tmp.path().join("out2");
    let p2 = pack_web_bundle(&input, &make_opts(out2.clone(), HostingAdapter::Cloudflare))
        .expect("pack v2");
    assert_eq!(p2.manifest.dictionaries.len(), 1);
    let dict_rec = &p2.manifest.dictionaries[0];
    assert_eq!(dict_rec.dict_sha256, sha256_hex(&v1));

    let dcb_bytes = fs::read(out2.join(&dict_rec.dcb_path)).expect("read .dcb");
    assert_eq!(decode_dcb(&dcb_bytes, &v1).expect("decode .dcb"), v2);

    let wasm_br = p2.manifest.wasm.as_ref().expect("wasm").br_bytes.expect("br");
    assert!(
        dict_rec.dcb_bytes * 5 < wasm_br,
        "expected .dcb ({}) << standalone .br ({})",
        dict_rec.dcb_bytes,
        wasm_br
    );

    let headers_file = fs::read_to_string(out2.join("_headers")).expect("read _headers");
    assert!(headers_file.contains("Use-As-Dictionary: match=\"/assets/app.*.wasm\""));
    assert!(headers_file.contains("Link: </assets/app."));
}

#[test]
fn step_cache_does_not_cache_skipped_wasm_opt_or_bypass_strict_tools() {
    if std::env::var_os("NV_TEST_EMPTY_PATH_CHILD").is_none() {
        let exe = std::env::current_exe().expect("current_exe");
        let out = std::process::Command::new(exe)
            .args([
                "--exact",
                "step_cache_does_not_cache_skipped_wasm_opt_or_bypass_strict_tools",
                "--nocapture",
            ])
            .env("PATH", "")
            .env_remove("WASM_OPT")
            .env_remove("WASM_TOOLS")
            .env("NV_TEST_EMPTY_PATH_CHILD", "1")
            .output()
            .expect("spawn child test");
        assert!(
            out.status.success(),
            "child test failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        return;
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let cache_dir = tmp.path().join("nv-web-cache");
    fs::create_dir_all(&src).expect("mkdir");
    let entry = write_js_entry(&src);
    let wasm = src.join("app_bg.wasm");
    fs::write(&wasm, synthetic_wasm(1024, 0x42)).expect("write wasm");
    let input = BundleInput::single_wasm_bindgen(entry, wasm);

    let make_opts = |out: std::path::PathBuf, strict_tools: bool| {
        let mut opts = PackOptions::release(out);
        opts.cache_dir = Some(cache_dir.clone());
        opts.wasm_opt = WasmOptOptions {
            sort_funcs: true,
            run_wasm_opt: true,
            strict_tools,
            ..Default::default()
        };
        opts
    };

    // 1. Non-strict build with missing tools succeeds with skipped-tool warnings and does NOT cache.
    let first = pack_web_bundle(&input, &make_opts(tmp.path().join("dist1"), false))
        .expect("non-strict 1");
    assert_eq!(first.cache_stats.wasm_opt_hits, 0);
    assert_eq!(first.cache_stats.wasm_opt_misses, 1);
    assert!(
        first.warnings.iter().any(|w| w.contains("wasm-tools"))
            && first.warnings.iter().any(|w| w.contains("wasm-opt")),
        "expected skipped-tool warnings, got: {:?}",
        first.warnings
    );

    // 2. Repeating non-strict build still misses cache and still emits skipped-tool warnings.
    let second = pack_web_bundle(&input, &make_opts(tmp.path().join("dist2"), false))
        .expect("non-strict 2");
    assert_eq!(second.cache_stats.wasm_opt_hits, 0);
    assert_eq!(second.cache_stats.wasm_opt_misses, 1);
    assert!(!second.warnings.is_empty(), "must still emit skipped-tool warnings");

    // 3. Subsequent strict_tools=true build MUST fail instead of hitting a skipped-tool cache entry.
    let strict_err = pack_web_bundle(&input, &make_opts(tmp.path().join("dist3"), true))
        .expect_err("strict_tools=true must fail when tools are missing");
    assert!(
        strict_err.to_string().contains("wasm-tools") || strict_err.to_string().contains("wasm-opt"),
        "unexpected error: {strict_err}"
    );
}
