use super::*;
use nativeview_web_delivery::manifest::{AssetRecord, JsFallbackAssets};

fn sample_manifest() -> AssetManifest {
    AssetManifest {
        wasm: Some(AssetRecord {
            path: "assets/nativeview_docs_site.112233445566.wasm".into(),
            hash: "112233445566".into(),
            raw_bytes: 250000,
            gz_bytes: Some(90000),
            br_bytes: Some(72000),
            integrity: Some("sha384-wasmHash".into()),
        }),
        ..AssetManifest::new(AssetRecord {
            path: "assets/nativeview_docs_site.a1b2c3d4e5f6.js".into(),
            hash: "a1b2c3d4e5f6".into(),
            raw_bytes: 12000,
            gz_bytes: Some(4000),
            br_bytes: Some(3200),
            integrity: Some("sha384-jsHash".into()),
        })
    }
}

#[test]
fn hydration_bootstrap_script_inlines_hashed_entry_and_escapes_strings() {
    let manifest = sample_manifest();
    let empty = hydration_bootstrap_script("", &manifest, "", &RoutePreloads::default());
    assert!(!empty.contains("__NV_DEMOS_MANIFEST__"));
    assert!(empty.contains("from \"/assets/nativeview_docs_site.a1b2c3d4e5f6.js\""));
    assert!(
        !empty.contains(API_MANIFEST_FILE_NAME),
        "custom route bootstrap must not fetch api-manifest.nv-api: {empty}"
    );
    assert!(empty.contains(
        "hydrate_docs_app(\"app\", \"\", \"\", undefined, undefined, undefined, undefined, undefined, undefined)"
    ));
    assert!(empty.contains("engine: \"wasm\""));

    let script = hydration_bootstrap_script(
        "/nv",
        &manifest,
        "progress=data/progress.aaa.nv-data",
        &RoutePreloads {
            nav_manifest: Some("pages/manifest.nv-nav"),
            initial_page: Some("pages/quickstart.bbb.nv-page"),
            has_api_index: true,
            ..Default::default()
        },
    );
    assert!(script.contains("from \"/nv/assets/nativeview_docs_site.a1b2c3d4e5f6.js\""));
    assert!(script.contains("fetch(\"/nv/pages/manifest.nv-nav\")"));
    assert!(script.contains("fetch(\"/nv/pages/quickstart.bbb.nv-page\")"));
    assert!(script.contains(&format!("fetch(\"/nv/{API_MANIFEST_FILE_NAME}\")")));
    assert!(!script.contains("apiShard"));
    assert!(script.contains("const _navManifest = await navManifest;"));
    assert!(script.contains("const _initialPage = await initialPage;"));
    assert!(script.contains("const _apiIndex = await apiIndex;"));
    assert!(script.contains("while (document.__nvHost?.nav?.app) await document.__nvHost.nav.app;"));
    assert!(script.contains(
        "hydrate_docs_app(\"app\", \"/nv\", \"progress=data/progress.aaa.nv-data\", _navManifest, _page, _prog, _bench, _api, _shard)"
    ));
    assert!(script.contains("let _page = _initialPage, _prog = undefined, _bench = undefined, _api = _apiIndex, _shard = undefined;"));
    assert_eq!(script.matches("</script>").count(), 1, "script breakout detected: {script}");
    assert!(!script.contains("<!--"), "raw HTML comment leaked into script: {script}");

    let shard_script = hydration_bootstrap_script(
        "/nv",
        &manifest,
        "",
        &RoutePreloads {
            has_api_index: true,
            api_crate_shard: Some("nativeview-camera"),
            ..Default::default()
        },
    );
    assert!(shard_script.contains(&format!("fetch(\"/nv/{API_MANIFEST_FILE_NAME}\")")));
    assert!(shard_script.contains("fetch(\"/nv/api/rust/nativeview-camera.nv-api\")"));
    assert!(shard_script.contains("_api = _apiIndex, _shard = _apiShard;"));
    assert!(shard_script.contains("_api, _shard)"));

    let breakout = hydration_bootstrap_script(
        "/",
        &manifest,
        "x=</script><!--y-->",
        &RoutePreloads {
            has_api_index: true,
            ..Default::default()
        },
    );
    assert!(breakout.contains(&format!("fetch(\"/{API_MANIFEST_FILE_NAME}\")")));
    assert!(!breakout.contains(&format!("fetch(\"//{API_MANIFEST_FILE_NAME}\")")));
    assert!(breakout.contains("x=\\u003c/script\\u003e\\u003c!--y--\\u003e"));
    assert_eq!(breakout.matches("</script>").count(), 1, "module script breakout: {breakout}");
    assert!(!breakout.contains("<!--"), "HTML comment leaked into module script: {breakout}");
}

#[test]
fn hydration_bootstrap_script_supports_dual_and_js_only_engines() {
    let mut dual = sample_manifest();
    let wasm_entry = std::mem::replace(
        &mut dual.entry,
        AssetRecord {
            path: "assets/nativeview_docs_site.boot.cccccccccccc.js".into(),
            hash: "cccccccccccc".into(),
            raw_bytes: 900,
            gz_bytes: Some(450),
            br_bytes: Some(380),
            integrity: Some("sha384-bootHash".into()),
        },
    );
    dual.chunks.push(wasm_entry);
    dual.wasm_chunks.insert(
        "docs_landing".into(),
        AssetRecord {
            path: "assets/chunk_docs_landing.dddddddddddd.wasm".into(),
            hash: "dddddddddddd".into(),
            raw_bytes: 50000,
            gz_bytes: Some(20000),
            br_bytes: Some(15000),
            integrity: Some("sha384-landingWasm".into()),
        },
    );
    let mut js_chunks = std::collections::BTreeMap::new();
    js_chunks.insert(
        "docs_landing".into(),
        AssetRecord {
            path: "assets/chunk_docs_landing.eeeeeeeeeeee.js".into(),
            hash: "eeeeeeeeeeee".into(),
            raw_bytes: 60000,
            gz_bytes: Some(18000),
            br_bytes: Some(14000),
            integrity: Some("sha384-landingJs".into()),
        },
    );
    dual.js_fallback = Some(JsFallbackAssets {
        shim: AssetRecord {
            path: "assets/shim.aaaaaaaaaaaa.js".into(),
            hash: "aaaaaaaaaaaa".into(),
            raw_bytes: 50000,
            gz_bytes: Some(15000),
            br_bytes: Some(12000),
            integrity: Some("sha384-shimHash".into()),
        },
        app: AssetRecord {
            path: "assets/nativeview_docs_site.fallback.bbbbbbbbbbbb.js".into(),
            hash: "bbbbbbbbbbbb".into(),
            raw_bytes: 200000,
            gz_bytes: Some(60000),
            br_bytes: Some(45000),
            integrity: Some("sha384-appHash".into()),
        },
        shared: Some(AssetRecord {
            path: "assets/shared.ffffffffffff.js".into(),
            hash: "ffffffffffff".into(),
            raw_bytes: 30000,
            gz_bytes: Some(10000),
            br_bytes: Some(8000),
            integrity: Some("sha384-sharedHash".into()),
        }),
        chunks: js_chunks,
    });

    let dual_script =
        hydration_bootstrap_script("/nv", &dual, "", &RoutePreloads::default());
    assert!(
        dual_script.contains("import init from \"/nv/assets/nativeview_docs_site.boot.cccccccccccc.js\""),
        "{dual_script}"
    );
    assert!(dual_script.contains("const mod = await init();"), "{dual_script}");
    assert!(dual_script.contains("mod.hydrate_docs_app("), "{dual_script}");
    assert!(dual_script.contains("globalThis.__nvWebEngine || \"wasm\""), "{dual_script}");
    assert!(!dual_script.contains("loadScript"), "{dual_script}");
    assert_eq!(dual_script.matches("</script>").count(), 1);

    // Dual-mode `<head>`: static `<link>` preloads ONLY boot.js (so `--jitless` fetches 0 bytes
    // of `.wasm`), while `<script data-nv-wasm-preload>` gates WASM + route wasm_chunks behind
    // `typeof WebAssembly === "object"`, and `<script data-nv-chunks>` exposes initial_chunks.
    let dual_preloads = docs_head_preloads(
        "/nv",
        &dual,
        &RoutePreloads {
            initial_chunks: &["docs_landing"],
            ..Default::default()
        },
    );
    assert!(dual_preloads.contains("rel=\"modulepreload\" href=\"/nv/assets/nativeview_docs_site.boot.cccccccccccc.js\""));
    assert!(!dual_preloads.contains("rel=\"preload\" href=\"/nv/assets/nativeview_docs_site.112233445566.wasm\""));
    assert!(dual_preloads.contains("<script data-nv-wasm-preload>if(typeof WebAssembly===\"object\")"));
    assert!(dual_preloads.contains("nativeview_docs_site.a1b2c3d4e5f6.js"));
    assert!(dual_preloads.contains("nativeview_docs_site.112233445566.wasm"));
    assert!(dual_preloads.contains("chunk_docs_landing.dddddddddddd.wasm"));
    assert!(dual_preloads.contains("<script data-nv-chunks>(document.__nvHost??={})._initialChunks=[\"docs_landing\"];</script>"));
    assert!(!dual_preloads.contains("shim.aaaaaaaaaaaa.js"));
    assert!(!dual_preloads.contains("fallback.bbbbbbbbbbbb.js"));

    // JS-only mode omits WASM and preloads boot + shim + app (+ shared + route chunk when initial_chunks set).
    let mut js_only = dual;
    js_only.wasm = None;
    js_only.chunks.clear();
    js_only.wasm_chunks.clear();
    let js_script =
        hydration_bootstrap_script("/nv", &js_only, "", &RoutePreloads::default());
    assert!(
        js_script.contains("import init from \"/nv/assets/nativeview_docs_site.boot.cccccccccccc.js\""),
        "{js_script}"
    );
    let js_preloads_no_chunks = docs_head_preloads("/nv", &js_only, &RoutePreloads::default());
    assert!(js_preloads_no_chunks.contains("shim.aaaaaaaaaaaa.js"));
    assert!(js_preloads_no_chunks.contains("fallback.bbbbbbbbbbbb.js"));
    assert!(!js_preloads_no_chunks.contains("shared.ffffffffffff.js"));
    assert!(!js_preloads_no_chunks.contains("chunk_docs_landing"));
    assert!(!js_preloads_no_chunks.contains("data-nv-wasm-preload"));

    let js_preloads_with_chunk = docs_head_preloads(
        "/nv",
        &js_only,
        &RoutePreloads {
            initial_chunks: &["docs_landing"],
            ..Default::default()
        },
    );
    assert!(js_preloads_with_chunk.contains("shared.ffffffffffff.js"));
    assert!(js_preloads_with_chunk.contains("chunk_docs_landing.eeeeeeeeeeee.js"));
    assert!(js_preloads_with_chunk.contains("<script data-nv-chunks>(document.__nvHost??={})._initialChunks=[\"docs_landing\"];</script>"));
}

#[test]
fn docs_head_preloads_emits_hashed_js_wasm_chunks_and_optional_api_index() {
    let mut manifest = sample_manifest();
    manifest.wasm_chunks.insert(
        "docs_progress".into(),
        AssetRecord {
            path: "assets/chunk_docs_progress.998877665544.wasm".into(),
            hash: "998877665544".into(),
            raw_bytes: 40000,
            gz_bytes: Some(15000),
            br_bytes: Some(12000),
            integrity: Some("sha384-progHash".into()),
        },
    );
    let without_api = docs_head_preloads("", &manifest, &RoutePreloads::default());
    assert!(without_api.contains("<link rel=\"modulepreload\" href=\"/assets/nativeview_docs_site.a1b2c3d4e5f6.js\" integrity=\"sha384-jsHash\" crossorigin=\"anonymous\">"));
    assert!(without_api.contains("<link rel=\"preload\" href=\"/assets/nativeview_docs_site.112233445566.wasm\" as=\"fetch\" integrity=\"sha384-wasmHash\" crossorigin>"));
    assert!(!without_api.contains("chunk_docs_progress"));
    assert!(!without_api.contains("data-nv-chunks"));
    assert!(!without_api.contains(API_MANIFEST_FILE_NAME));

    let with_chunk = docs_head_preloads(
        "/nv",
        &manifest,
        &RoutePreloads {
            initial_chunks: &["docs_progress"],
            nav_manifest: Some("pages/manifest.nv-nav"),
            progress_data: Some("data/progress.aaa.nv-data"),
            ..Default::default()
        },
    );
    assert!(with_chunk.contains("chunk_docs_progress.998877665544.wasm"));
    assert!(with_chunk.contains("<script data-nv-chunks>(document.__nvHost??={})._initialChunks=[\"docs_progress\"];</script>"));
    assert!(with_chunk.contains("<link rel=\"preload\" href=\"/nv/pages/manifest.nv-nav\" as=\"fetch\" crossorigin>"));
    assert!(with_chunk.contains("<link rel=\"preload\" href=\"/nv/data/progress.aaa.nv-data\" as=\"fetch\" crossorigin>"));

    let with_api = docs_head_preloads(
        "/nv",
        &manifest,
        &RoutePreloads {
            has_api_index: true,
            ..Default::default()
        },
    );
    assert!(with_api.contains(&format!("<link rel=\"preload\" href=\"/nv/{API_MANIFEST_FILE_NAME}\" as=\"fetch\" crossorigin>")));
    assert!(!with_api.contains("/api/"));

    let with_shard = docs_head_preloads(
        "/nv",
        &manifest,
        &RoutePreloads {
            initial_page: Some("pages/modules.aaa.nv-page"),
            has_api_index: true,
            api_crate_shard: Some("nativeview-camera"),
            ..Default::default()
        },
    );
    assert!(with_shard.contains(&format!("<link rel=\"preload\" href=\"/nv/{API_MANIFEST_FILE_NAME}\" as=\"fetch\" crossorigin>")));
    assert!(with_shard.contains("<link rel=\"preload\" href=\"/nv/api/rust/nativeview-camera.nv-api\" as=\"fetch\" crossorigin>"));
    assert!(with_shard.contains("<meta name=\"nv-page\" content=\"/nv/pages/modules.aaa.nv-page\">"));
    assert!(with_shard.contains(&format!("<meta name=\"nv-api\" content=\"/nv/{API_MANIFEST_FILE_NAME}\">")));
    assert!(with_shard.contains("<meta name=\"nv-api-shard\" content=\"/nv/api/rust/nativeview-camera.nv-api\">"));

    let metas_only = docs_route_preload_metas(
        "/",
        Some("pages/modules.aaa.nv-page"),
        true,
        None,
    );
    assert!(metas_only.contains("<meta name=\"nv-page\" content=\"/pages/modules.aaa.nv-page\">"));
    assert!(metas_only.contains(&format!("<meta name=\"nv-api\" content=\"/{API_MANIFEST_FILE_NAME}\">")));
    assert!(!metas_only.contains("nv-api-shard"));
    assert!(!metas_only.contains("//pages/"));

    let root_slash = docs_head_preloads(
        "/",
        &manifest,
        &RoutePreloads {
            has_api_index: true,
            ..Default::default()
        },
    );
    assert!(root_slash.contains(&format!("<link rel=\"preload\" href=\"/{API_MANIFEST_FILE_NAME}\" as=\"fetch\" crossorigin>")));
    assert!(!root_slash.contains(&format!("href=\"//{API_MANIFEST_FILE_NAME}\"")));
}

#[test]
fn docs_chrome_preloads_and_declares_self_hosted_fonts() {
    let chrome = docs_head_chrome("/nv");
    assert!(chrome.contains("<link rel=\"preload\" href=\"/nv/assets/fonts/inter-latin.woff2\" as=\"font\" type=\"font/woff2\" crossorigin>"));
    let css = docs_chrome_css("/nv");
    for (family, file) in [("Inter", "inter-latin"), ("JetBrains Mono", "jetbrains-mono-latin")] {
        assert!(
            css.contains(&format!("@font-face{{font-family:\"{family}\";src:url(\"/nv/assets/fonts/{file}.woff2\")")),
            "{css}"
        );
    }
    assert_eq!(css.matches("font-display:swap").count(), 2, "{css}");
}

/// The styles of views are in layers, and a rule outside of all layers wins over them. Such a rule may only be for one place
/// of the site. One for every link took the color and the underline from the links in texts.
#[test]
fn no_rule_of_the_site_is_stronger_than_the_styles_of_its_views() {
    let css = docs_chrome_css("");
    let (before, rest) = css.split_once("@layer nv-base{").expect("what holds for all elements of a kind");
    let (base, after) = rest.split_once("}}").expect("the end of the layer");
    assert!(base.contains("cursor:pointer") && base.contains("font-family:"), "{base}");
    let rules = [before, after].into_iter().flat_map(|css| css.split_inclusive('}'));
    for (selectors, _) in rules.filter_map(|rule| rule.split_once('{')) {
        for selector in selectors.split(',') {
            let is_for_one_place = ["@font-face", "html", "body", "#app", "[data-testid"].iter().any(|start| selector.starts_with(start));
            assert!(is_for_one_place, "{selector}");
        }
    }
}

#[test]
fn minimal_favicon_ico_has_valid_header_and_size() {
    let ico = build_minimal_favicon_ico();
    assert_eq!(ico.len(), 198);
    assert_eq!(&ico[0..6], &[0, 0, 1, 0, 1, 0]);
    assert_eq!(ico[6], 16);
    assert_eq!(ico[7], 16);
    assert_eq!(u32::from_le_bytes(ico[14..18].try_into().unwrap()), 176);
    assert_eq!(u32::from_le_bytes(ico[18..22].try_into().unwrap()), 22);
}

#[test]
fn hydration_bootstrap_script_loads_swapped_route_chunks_after_pre_hydration_nav() {
    let manifest = sample_manifest();
    let json = format_route_chunks_json(&[
        ("/", &["docs_landing"]),
        ("/progress/", &["docs_progress"]),
        ("/empty", &[]),
        ("/</script><!--", &["bad</script>"]),
    ]);
    assert!(json.contains("\"/\":[\"docs_landing\"]"), "{json}");
    assert!(json.contains("\"/progress\":[\"docs_progress\"]"), "{json}");
    assert!(!json.contains("/empty"), "{json}");
    assert!(!json.contains("</script>"), "{json}");
    assert!(!json.contains("<!--"), "{json}");

    let preloads = RoutePreloads {
        nav_manifest: Some("pages/manifest.nv-nav"),
        initial_page: Some("pages/home.aaa.nv-page"),
        has_api_index: true,
        api_crate_shard: Some("nativeview-view"),
        route_chunks_json: Some(&json),
        ..Default::default()
    };
    let assert_sync_script = |script: &str, hydrate_call: &str| {
        let resolve_pos = script.find("const _apiShard = await apiShard;").expect("hoisted preload await");
        let loop_pos = script.find("for (;;)").expect("re-entrant nav/chunk loop");
        let nav_pos = script.find("while (document.__nvHost?.nav?.app)").expect("nav await");
        let load_pos = script.find("document.__nvHost.loadChunk(id)").expect("post-nav chunk load");
        let break_pos = script
            .find("if (!document.__nvHost?.nav?.app && _normPath() === _np && _meta(\"nv-page\") === _pu && _meta(\"nv-api\") === _au && _meta(\"nv-api-shard\") === _su && _chunksFor(_np).join(\",\") === _ck) break;")
            .expect("post-load recheck");
        let hyd_pos = script.find(hydrate_call).expect("hydrate call");
        assert!(resolve_pos < loop_pos && loop_pos < nav_pos && nav_pos < load_pos && load_pos < break_pos && break_pos < hyd_pos, "{script}");
        let after_break = &script[break_pos..hyd_pos + hydrate_call.len() + 120];
        assert!(!after_break.contains("await "), "no await may occur between loop exit and hydrate_docs_app: {after_break}");
        assert!(script.contains("const _nb = \"/nv\";"), "normalize_base_path must add leading slash: {script}");
        assert!(script.contains("location.pathname === _nb || location.pathname.startsWith(_nb + \"/\")"), "{script}");
        assert!(script.contains("add(document.__nvHost?._initialChunks);"), "{script}");
        assert!(script.contains("Object.hasOwn(_rm, np)"), "{script}");
        assert!(script.contains("_hasChunk(id) && !document.__nvHost?.isChunkLoaded?.(id)"), "{script}");
        assert!(script.contains("_meta(\"nv-page\")"), "{script}");
        assert!(script.contains("_meta(\"nv-api\")"), "{script}");
        assert!(script.contains("_meta(\"nv-api-shard\")"), "{script}");
        assert!(script.contains("_binCache.set(\"nv/pages/home.aaa.nv-page\", _initialPage)"), "{script}");
        assert!(script.contains("_page = undefined; _pageUrl = \"\";"), "{script}");
        assert!(script.contains("_fetchBin(_ds.get(\"progress\"))"), "{script}");
        assert!(script.contains("_fetchBin(_ds.get(\"benchmarks\"))"), "{script}");
        assert!(script.contains("_page, _prog, _bench, _api, _shard"), "{script}");
        assert_eq!(script.matches("</script>").count(), 1, "{script}");
    };

    // Pure-WASM script with non-leading-slash base_path ("nv/") and all preloads populated.
    let script = hydration_bootstrap_script(
        "nv/",
        &manifest,
        "progress=data/progress.aaa.nv-data;benchmarks=data/benchmarks.bbb.nv-data",
        &preloads,
    );
    assert_sync_script(&script, "hydrate_docs_app(");

    // Dual/JS-fallback script parity.
    let mut dual = sample_manifest();
    dual.js_fallback = Some(JsFallbackAssets {
        shim: AssetRecord { path: "assets/shim.a.js".into(), hash: "a".into(), raw_bytes: 1, gz_bytes: None, br_bytes: None, integrity: None },
        app: AssetRecord { path: "assets/app.b.js".into(), hash: "b".into(), raw_bytes: 1, gz_bytes: None, br_bytes: None, integrity: None },
        shared: None,
        chunks: Default::default(),
    });
    let dual_script = hydration_bootstrap_script(
        "nv/",
        &dual,
        "progress=data/progress.aaa.nv-data;benchmarks=data/benchmarks.bbb.nv-data",
        &preloads,
    );
    assert_sync_script(&dual_script, "mod.hydrate_docs_app(");

    // Unsplit build (no route_chunks_json) still emits dataset sync when encoded_data_srcs is non-empty.
    let unsplit = hydration_bootstrap_script(
        "",
        &manifest,
        "progress=data/progress.aaa.nv-data;benchmarks=data/benchmarks.bbb.nv-data",
        &RoutePreloads::default(),
    );
    assert!(unsplit.contains("const _rm = {};"), "{unsplit}");
    assert!(unsplit.contains("for (;;)"), "{unsplit}");
    assert!(unsplit.contains("_fetchBin(_ds.get(\"progress\"))"), "{unsplit}");
    assert!(unsplit.contains("_fetchBin(_ds.get(\"benchmarks\"))"), "{unsplit}");
}
