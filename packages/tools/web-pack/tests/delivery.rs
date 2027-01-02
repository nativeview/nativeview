//! Integration tests for Phase 3B delivery features in `nativeview-web-pack`:
//! - RFC 8288 `103 Early Hints` `Link` headers
//! - Step-level `xxh64` build cache skipping `wasm-opt` and `brotli` on unchanged `.wasm`
//! - RFC 9842 `.dcb` compression dictionary generation inside `pack_web_bundle`
//! - Hosting adapters (`_headers` / `vercel.json` / `static`)

#![cfg(test)]
#![cfg(feature = "bundle")]

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use nativeview_hash::sha256_hex;
use nativeview_web_delivery::boot_plan::{ImagePreloadSpec, SpeculationPolicy, WebBootPlan};
use nativeview_web_delivery::manifest::{ImageVariantRecord, ResponsiveImageRecord};
use nativeview_web_pack::dictionary::decode_dcb;
use nativeview_web_pack::hosting::{HostingAdapter, HostingConfigOptions};
use nativeview_web_pack::html::rewrite_standalone_html_with_plan;
use nativeview_web_pack::wasm_opt::WasmOptOptions;
use nativeview_web_pack::{BundleInput, ExtraAssetInput, PackOptions, pack_web_bundle};

/// A valid module whose one custom section holds `len` bytes that do not compress.
fn synthetic_wasm(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed;
    let noise: Vec<u8> = (0..len)
        .map(|_| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 56) as u8
        })
        .collect();
    let mut module = wasm_encoder::Module::new();
    module.section(&wasm_encoder::CustomSection { name: "noise".into(), data: noise.into() });
    module.finish()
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

#[test]
fn font_packing_inlines_small_critical_woff2_and_preloads_large_critical_external_only() {
    use nativeview_web_pack::html::rewrite_standalone_html;
    use nativeview_web_delivery::font::{DEFAULT_INLINE_FONT_MAX_BYTES, FontDelivery, FontDisplay};
    use nativeview_web_pack::font::FontAssetSpec;

    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let out = tmp.path().join("dist");
    fs::create_dir_all(&src).expect("mkdir");

    let entry = write_js_entry(&src);
    let wasm = src.join("app_bg.wasm");
    fs::write(&wasm, synthetic_wasm(256, 11)).expect("write wasm");

    // 1. Small critical font (<= 32 KiB): must be base64-inlined with font-display: block and NO preload.
    let small_woff2 = src.join("geist.woff2");
    let small_bytes = vec![0x77, 0x4F, 0x46, 0x32, 0x01, 0x02, 0x03, 0x04];
    fs::write(&small_woff2, &small_bytes).expect("write small woff2");

    // 2. Large critical font (> 32 KiB): must be external hashed .woff2 with high-priority preload + Early Hints.
    let large_woff2 = src.join("display.woff2");
    let mut large_bytes = vec![0x77, 0x4F, 0x46, 0x32];
    large_bytes.resize(DEFAULT_INLINE_FONT_MAX_BYTES + 128, 0xAB);
    fs::write(&large_woff2, &large_bytes).expect("write large woff2");

    // 3. Secondary non-critical font (even if small): must be external with NO high-priority preload.
    let mono_woff2 = src.join("mono.woff2");
    fs::write(&mono_woff2, b"wOF2-secondary-mono").expect("write mono woff2");

    let mut input = BundleInput::single_wasm_bindgen(entry, wasm);
    input.fonts = vec![
        FontAssetSpec {
            weight: "100 900".to_owned(),
            unicode_range: Some("U+0000-00FF".to_owned()),
            ..FontAssetSpec::critical("Geist", small_woff2.clone())
        },
        FontAssetSpec {
            weight: "700".to_owned(),
            ..FontAssetSpec::critical("DisplaySerif", large_woff2.clone())
        },
        FontAssetSpec {
            weight: "400".to_owned(),
            display: Some(FontDisplay::Swap),
            ..FontAssetSpec::secondary("JetBrains Mono", mono_woff2.clone())
        },
    ];

    let mut opts = PackOptions::release(out.clone());
    opts.wasm_opt = WasmOptOptions {
        sort_funcs: false,
        run_wasm_opt: false,
        strict_tools: false,
        ..Default::default()
    };
    opts.hosting_adapter = Some(HostingAdapter::Cloudflare);
    opts.hosting_options = HostingConfigOptions::default();

    let packed = pack_web_bundle(&input, &opts).expect("pack with fonts");
    assert_eq!(packed.manifest.fonts.len(), 3);

    // Verify inlined critical font.
    let f_small = &packed.manifest.fonts[0];
    assert_eq!(f_small.family, "Geist");
    assert!(f_small.is_inlined());
    assert!(!f_small.needs_critical_preload());
    assert_eq!(f_small.display, FontDisplay::Block);
    assert_eq!(f_small.unicode_range.as_deref(), Some("U+0000-00FF"));
    match &f_small.delivery {
        FontDelivery::Inlined { data_uri, raw_bytes } => {
            assert!(data_uri.starts_with("data:font/woff2;base64,"), "{data_uri}");
            assert_eq!(*raw_bytes, small_bytes.len() as u64);
        }
        other => panic!("expected inlined small critical font, got {other:?}"),
    }
    // No `geist.*.woff2` emitted on disk.
    let emitted_names: Vec<String> = fs::read_dir(out.join("assets"))
        .expect("read assets")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    assert!(
        !emitted_names.iter().any(|n| n.starts_with("geist.")),
        "inlined font must not be written to assets/: {emitted_names:?}"
    );

    // Verify large critical external font.
    let f_large = &packed.manifest.fonts[1];
    assert_eq!(f_large.family, "DisplaySerif");
    assert!(!f_large.is_inlined());
    assert!(f_large.needs_critical_preload());
    assert_eq!(f_large.display, FontDisplay::Optional);
    let large_asset = f_large.external_asset().expect("large external asset");
    assert!(large_asset.path.starts_with("assets/display."));
    assert!(large_asset.path.ends_with(".woff2"));
    assert!(out.join(&large_asset.path).is_file());
    // WOFF2 is already Brotli-compressed, so no redundant .br/.gz sidecars are written.
    assert!(large_asset.br_bytes.is_none());
    assert!(large_asset.gz_bytes.is_none());

    // Verify non-critical secondary font.
    let f_mono = &packed.manifest.fonts[2];
    assert_eq!(f_mono.family, "JetBrains Mono");
    assert!(!f_mono.is_inlined());
    assert!(!f_mono.needs_critical_preload());
    assert_eq!(f_mono.display, FontDisplay::Swap);
    let mono_asset = f_mono.external_asset().expect("mono external asset");
    assert!(out.join(&mono_asset.path).is_file());

    // Preload tags and Early Hints Link header include ONLY the large critical external font.
    let preloads = packed.manifest.head_preload_tags("/");
    let expected_large_link = format!(
        "<link rel=\"preload\" href=\"/{}\" as=\"font\" type=\"font/woff2\" crossorigin fetchpriority=\"high\">",
        large_asset.path
    );
    assert!(preloads.contains(&expected_large_link), "preloads:\n{preloads}");
    assert!(!preloads.contains("geist"), "inlined font must not be preloaded:\n{preloads}");
    assert!(!preloads.contains(&mono_asset.path), "non-critical font must not be preloaded:\n{preloads}");

    let early_hints = packed.manifest.early_hints_link_header("/");
    assert!(
        early_hints.contains(&format!(
            "</{}>; rel=preload; as=font; type=font/woff2; crossorigin; fetchpriority=high",
            large_asset.path
        )),
        "early hints:\n{early_hints}"
    );
    assert!(!early_hints.contains(&mono_asset.path), "early hints:\n{early_hints}");

    // Cloudflare `_headers` carries immutable caching for `/assets/*` and Early Hints `Link:` for the large font.
    let headers_file = fs::read_to_string(out.join("_headers")).expect("read _headers");
    assert!(headers_file.contains("Cache-Control: public, max-age=31536000, immutable"));
    assert!(headers_file.contains("rel=preload; as=font; type=font/woff2; crossorigin; fetchpriority=high"));

    // `rewrite_standalone_html` injects `<style data-nv-fonts>` and external font preload idempotently.
    let html = "<!doctype html><html><head><title>Font Test</title></head><body><script type=\"module\" src=\"./pkg/app.js\"></script></body></html>";
    let rewritten = rewrite_standalone_html(html, "app", &packed.manifest, "/");
    assert!(rewritten.contains("<style data-nv-fonts>"), "{rewritten}");
    assert!(rewritten.contains("font-family:\"Geist\""), "{rewritten}");
    assert!(rewritten.contains("data:font/woff2;base64,"), "{rewritten}");
    assert!(rewritten.contains("font-display:block"), "{rewritten}");
    assert!(rewritten.contains("unicode-range:U+0000-00FF;"), "{rewritten}");
    assert!(rewritten.contains(&expected_large_link), "{rewritten}");
    assert!(rewritten.contains(&format!("url(\"/{}\")", large_asset.path)), "{rewritten}");
    assert!(rewritten.contains(&format!("url(\"/{}\")", mono_asset.path)), "{rewritten}");
    assert_eq!(
        rewrite_standalone_html(&rewritten, "app", &packed.manifest, "/"),
        rewritten,
        "rewrite_standalone_html must be idempotent for fonts"
    );

    // Setting `inline_font_max_bytes = 0` forces even the small critical font to be external + preloaded.
    let out_no_inline = tmp.path().join("dist-no-inline");
    let mut opts_no_inline = PackOptions::release(out_no_inline.clone());
    opts_no_inline.wasm_opt = opts.wasm_opt.clone();
    opts_no_inline.inline_font_max_bytes = 0;
    let packed_no_inline = pack_web_bundle(&input, &opts_no_inline).expect("pack no inline");
    assert!(!packed_no_inline.manifest.fonts[0].is_inlined());
    assert!(packed_no_inline.manifest.fonts[0].needs_critical_preload());
    let small_ext = packed_no_inline.manifest.fonts[0]
        .external_asset()
        .expect("external when threshold 0");
    assert!(out_no_inline.join(&small_ext.path).is_file());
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
        first.warnings.iter().any(|w| w.contains("wasm-opt")),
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
        strict_err.to_string().contains("wasm-opt"),
        "unexpected error: {strict_err}"
    );
}

#[test]
fn image_srcset_skips_unsafe_and_repeated_widths_and_is_preloaded_once() {
    let variant = |path: &str, width: u32, mime: &str| ImageVariantRecord {
        path: path.into(),
        hash: String::new(),
        width,
        height: width * 9 / 16,
        mime: mime.into(),
        raw_bytes: 1,
    };
    let record = ResponsiveImageRecord {
        intrinsic_width: 1600,
        intrinsic_height: 900,
        original_mime: "image/webp".into(),
        fallback_path: "assets/hero-800.webp".into(),
        variants: vec![
            variant("assets/hero-1200.avif", 1200, "image/avif"),
            variant("assets/hero-600.avif", 600, "image/avif"),
            variant("assets/hero-600-dup.avif", 600, "image/avif"),
            variant("javascript:alert(1)", 900, "image/avif"),
            variant("//evil.example/a.avif", 950, "image/avif"),
            variant("assets/bad,comma.avif", 1000, "image/avif"),
            variant("assets/hero-800.webp", 800, "image/webp"),
        ],
    };
    assert_eq!(
        record.srcset_for_mime("image/avif", "/"),
        "/assets/hero-600.avif 600w, /assets/hero-1200.avif 1200w"
    );
    let srcset = record.srcset_for_mime("image/avif", "/app/");
    let expected = "/app/assets/hero-600.avif 600w, /app/assets/hero-1200.avif 1200w";
    assert_eq!(srcset, expected);

    let sizes = "(max-width: 768px) 100vw, 50vw";
    let plan = WebBootPlan::new("/app/")
        .with_speculation(SpeculationPolicy::Disabled)
        .with_image_preload(ImagePreloadSpec::new(
            srcset,
            Some(sizes.into()),
            Some("image/avif".into()),
        ));
    let html = "<!doctype html><html><head><title>App</title></head><body></body></html>";
    let once = rewrite_standalone_html_with_plan(html, "app", &plan);
    assert!(once.contains(&format!(
        "<link rel=\"preload\" as=\"image\" type=\"image/avif\" imagesrcset=\"{expected}\" imagesizes=\"{sizes}\">"
    )));
    assert_eq!(rewrite_standalone_html_with_plan(&once, "app", &plan), once);
}
