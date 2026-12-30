//! Regression tests for the inventory of published files, strict-budget reconciliation, `.dcb` and
//! `WasmDebugInfo::SourceMap` pruning, live sidecar protection, and directory/symlink safety.

use std::fs;
use std::path::Path;

use nativeview_web_pack::wasm_opt::{WasmDebugInfo, WasmOptOptions};
use nativeview_web_pack::{BundleInput, ExtraAssetInput, PackError, PackOptions, pack_web_bundle};

use super::support::{Graph, bundle, dir_entries, tree, write_wasm_loader_js};

#[test]
fn unsplit_to_split_prunes_initial_unsplit_wasm_js_and_sidecars() {
    for start_with_flag_disabled in [true, false] {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path();
        let mut opts = PackOptions::dev(root.join("dist"));
        opts.cache_dir = Some(root.join("cache"));
        opts.precompress = true;
        opts.emit_sri = true;

        // Build 1: initial unsplit pack (either via flag=false or a module without split exports).
        let mut initial_graph = Graph::default();
        if start_with_flag_disabled {
            opts.enable_wasm_split = false;
        } else {
            initial_graph.routes.clear();
        }
        let first = bundle(root, &initial_graph.wasm(), &opts);
        assert!(first.manifest.wasm_chunks.is_empty());
        let first_wasm = first.manifest.wasm.as_ref().expect("initial wasm").path.clone();
        let first_entry = first.manifest.entry.path.clone();

        let manual = opts.out_dir.join("assets/manual.012345abcdef.wasm");
        fs::write(&manual, b"manual-keep").expect("manual");

        // Build 2: transition Unsplit -> Split.
        opts.enable_wasm_split = true;
        let split_wasm = Graph::default().wasm();
        let second = bundle(root, &split_wasm, &opts);
        assert!(!second.manifest.wasm_chunks.is_empty());

        for stale in [
            first_wasm.clone(),
            format!("{first_wasm}.br"),
            format!("{first_wasm}.gz"),
            first_entry.clone(),
            format!("{first_entry}.br"),
            format!("{first_entry}.gz"),
        ] {
            assert!(
                !opts.out_dir.join(&stale).exists(),
                "stale initial unsplit file leaked after Unsplit -> Split: {stale}"
            );
        }

        let cold = tempfile::tempdir().expect("cold");
        let cold_opts = PackOptions {
            out_dir: cold.path().to_path_buf(),
            cache_dir: None,
            ..opts.clone()
        };
        let _ = bundle(root, &split_wasm, &cold_opts);
        let mut actual = tree(&opts.out_dir);
        actual.remove(Path::new("assets/manual.012345abcdef.wasm"));
        assert_eq!(actual, tree(cold.path()));
        assert_eq!(fs::read(&manual).expect("manual intact"), b"manual-keep");
    }
}

#[test]
fn stale_dcb_deltas_are_pruned_while_current_dcb_and_unowned_files_survive() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let mut opts = PackOptions::dev(root.join("dist"));
    opts.cache_dir = Some(root.join("cache"));
    opts.dictionary_history_dir = Some(root.join("dict-history"));
    opts.precompress = true;
    opts.enable_wasm_split = false;

    let mut graph = Graph {
        padding: 128,
        ..Graph::default()
    };
    let p1 = bundle(root, &graph.wasm(), &opts);
    assert!(p1.manifest.dictionaries.is_empty());

    let unowned_dcb = opts
        .out_dir
        .join("assets/unowned.012345abcdef.fedcba987654.dcb");
    let single_hash_dcb = opts.out_dir.join("assets/single.012345abcdef.dcb");
    fs::write(&unowned_dcb, b"keep-unowned-dcb").expect("unowned dcb");
    fs::write(&single_hash_dcb, b"keep-single-dcb").expect("single hash dcb");

    // Build 2 emits a .dcb against Build 1.
    graph.core += 1;
    let p2 = bundle(root, &graph.wasm(), &opts);
    assert_eq!(p2.manifest.dictionaries.len(), 1);
    let dcb_v2 = p2.manifest.dictionaries[0].dcb_path.clone();
    assert!(opts.out_dir.join(&dcb_v2).is_file());

    // Build 3 supersedes Build 2's .dcb and emits new deltas against Build 2 & Build 1.
    graph.core += 1;
    let p3 = bundle(root, &graph.wasm(), &opts);
    assert_eq!(p3.manifest.dictionaries.len(), 2);
    assert!(
        !opts.out_dir.join(&dcb_v2).exists(),
        "stale .dcb delta {dcb_v2} must be pruned"
    );
    for rec in &p3.manifest.dictionaries {
        assert!(opts.out_dir.join(&rec.dcb_path).is_file());
    }
    assert_eq!(fs::read(&unowned_dcb).expect("unowned"), b"keep-unowned-dcb");
    assert_eq!(
        fs::read(&single_hash_dcb).expect("single"),
        b"keep-single-dcb"
    );

    // Turning precompress off removes dictionaries from the manifest and prunes Build 3's .dcb.
    opts.precompress = false;
    let p4 = bundle(root, &graph.wasm(), &opts);
    assert!(p4.manifest.dictionaries.is_empty());
    for rec in &p3.manifest.dictionaries {
        assert!(
            !opts.out_dir.join(&rec.dcb_path).exists(),
            "stale .dcb {} must be pruned when precompress disables dictionaries",
            rec.dcb_path
        );
    }
    assert_eq!(fs::read(&unowned_dcb).expect("unowned"), b"keep-unowned-dcb");
}

#[cfg(unix)]
#[test]
fn stale_wasm_source_maps_and_sidecars_are_pruned_on_edit_and_strip() {
    use std::os::unix::fs::PermissionsExt as _;

    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let fake_opt = root.join("fake-wasm-opt.sh");
    fs::write(
        &fake_opt,
        r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "--version" ]]; then
  echo "wasm-opt version 999-sourcemap-test"
  exit 0
fi
out=""
map_out=""
src=""
prev=""
for arg in "$@"; do
  if [[ "$prev" == "-o" ]]; then
    out="$arg"
  elif [[ "$prev" == "--output-source-map" ]]; then
    map_out="$arg"
  elif [[ "$prev" == "--output-source-map-url" ]]; then
    :
  elif [[ "$arg" != -* ]]; then
    src="$arg"
  fi
  prev="$arg"
done
cp "$src" "$out"
if [[ -n "$map_out" ]]; then
  sig="$(cksum < "$src" | tr -s ' ' '_')"
  printf '{"version":3,"sources":["%s"],"names":[],"mappings":""}' "$sig" > "$map_out"
fi
"#,
    )
    .expect("write fake wasm-opt");
    fs::set_permissions(&fake_opt, fs::Permissions::from_mode(0o755)).expect("chmod");

    let mut opts = PackOptions::dev(root.join("dist"));
    opts.cache_dir = Some(root.join("cache"));
    opts.precompress = true;
    opts.enable_wasm_split = true;
    opts.wasm_opt = WasmOptOptions {
        sort_funcs: false,
        run_wasm_opt: true,
        strict_tools: true,
        wasm_opt_bin: Some(fake_opt.to_string_lossy().into_owned()),
        extra_passes: Vec::new(),
        debug_info: WasmDebugInfo::SourceMap {
            source_map_url: None,
        },
    };

    let mut graph = Graph::default();
    let p1 = bundle(root, &graph.wasm(), &opts);
    let primary_map_1 = p1
        .manifest
        .assets
        .get("app.wasm.map")
        .expect("primary map")
        .path
        .clone();
    let chunk_a_map_1 = p1
        .manifest
        .assets
        .get("chunk_a.wasm.map")
        .expect("chunk_a map")
        .path
        .clone();
    for p in [&primary_map_1, &chunk_a_map_1] {
        assert!(opts.out_dir.join(p).is_file());
        assert!(opts.out_dir.join(format!("{p}.br")).is_file());
        assert!(opts.out_dir.join(format!("{p}.gz")).is_file());
    }

    let unowned_map = opts.out_dir.join("assets/manual.012345abcdef.wasm.map");
    fs::write(&unowned_map, b"keep-manual-map").expect("unowned map");

    // Edit route `a` -> chunk_a's old `.wasm.map` + `.br` + `.gz` must be pruned while primary stays.
    graph.routes[0].2 += 1000;
    let p2 = bundle(root, &graph.wasm(), &opts);
    let chunk_a_map_2 = p2
        .manifest
        .assets
        .get("chunk_a.wasm.map")
        .expect("chunk_a map 2")
        .path
        .clone();
    assert_ne!(chunk_a_map_1, chunk_a_map_2);
    for stale in [
        chunk_a_map_1.clone(),
        format!("{chunk_a_map_1}.br"),
        format!("{chunk_a_map_1}.gz"),
    ] {
        assert!(
            !opts.out_dir.join(&stale).exists(),
            "stale source map {stale} must be pruned after edit"
        );
    }
    assert!(opts.out_dir.join(&chunk_a_map_2).is_file());
    assert!(opts.out_dir.join(&primary_map_1).is_file());
    assert!(opts.out_dir.join(format!("{primary_map_1}.br")).is_file());

    // Switching to Strip prunes every owned `.wasm.map` (+ sidecars) while leaving unowned maps.
    opts.wasm_opt.debug_info = WasmDebugInfo::Strip;
    let p3 = bundle(root, &graph.wasm(), &opts);
    assert!(p3.manifest.assets.is_empty());
    for rec in p2.manifest.assets.values() {
        for stale in [
            rec.path.clone(),
            format!("{}.br", rec.path),
            format!("{}.gz", rec.path),
        ] {
            assert!(
                !opts.out_dir.join(&stale).exists(),
                "source map {stale} must be pruned after switching to Strip"
            );
        }
    }
    assert_eq!(fs::read(&unowned_map).expect("unowned"), b"keep-manual-map");
}

#[test]
fn moving_asset_to_chunks_or_extra_assets_preserves_live_sidecars_and_prunes_when_uncompressed() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let src = root.join("src");
    fs::create_dir_all(&src).expect("src");

    let first_js = src.join("first.js");
    let second_js = src.join("second.js");
    let helper_js = src.join("helper.js");
    fs::write(&first_js, "export const first = 1;\n").expect("first");
    fs::write(&second_js, "export const second = 2;\n").expect("second");
    fs::write(&helper_js, "export const helper = 3;\n").expect("helper");

    let mut opts = PackOptions::dev(root.join("dist"));
    opts.cache_dir = Some(root.join("cache"));
    opts.precompress = true;

    // 1. An asset moves into `manifest.chunks` with precompress=true -> raw + .br + .gz stay live.
    let emitted_first = root.join("first.js");
    let cold = PackOptions::dev(root.join("cold"));
    let entry = pack_web_bundle(&BundleInput::js_only(first_js.clone()), &cold).expect("cold");
    fs::copy(cold.out_dir.join(&entry.manifest.entry.path), &emitted_first).expect("copy");
    let mut as_asset = BundleInput::js_only(second_js.clone());
    as_asset.extra_assets.push(ExtraAssetInput {
        logical_path: "first.js".to_owned(),
        source_path: emitted_first,
    });
    let p1 = pack_web_bundle(&as_asset, &opts).expect("p1");
    let first_path = p1.manifest.assets["first.js"].path.clone();

    let mut moved_to_chunk = BundleInput::js_only(second_js.clone());
    moved_to_chunk.chunks.push(first_js.clone());
    let p2 = pack_web_bundle(&moved_to_chunk, &opts).expect("p2");
    assert_eq!(p2.manifest.chunks.len(), 1);
    assert_eq!(p2.manifest.chunks[0].path, first_path);
    for live in [
        first_path.clone(),
        format!("{first_path}.br"),
        format!("{first_path}.gz"),
    ] {
        assert!(
            opts.out_dir.join(&live).is_file(),
            "moved chunk asset {live} must stay live"
        );
    }

    // 2. Removing the secondary chunk from `manifest.chunks` prunes raw + .br + .gz.
    let _p3 = pack_web_bundle(&BundleInput::js_only(second_js.clone()), &opts).expect("p3");
    for stale in [
        first_path.clone(),
        format!("{first_path}.br"),
        format!("{first_path}.gz"),
    ] {
        assert!(
            !opts.out_dir.join(&stale).exists(),
            "removed secondary chunk {stale} must be pruned"
        );
    }

    // 3. Moving an owned chunk into `extra_assets` with identical emitted bytes:
    //    - when precompress=true, `.br` and `.gz` sidecars MUST stay live.
    //    - when precompress=false, raw file stays live while stale `.br`/`.gz` ARE pruned.
    let exact_dir = root.join("exact");
    fs::create_dir_all(&exact_dir).expect("exact");
    for keep_precompress in [true, false] {
        let mut sub_opts = PackOptions::dev(root.join(format!("dist-extra-{keep_precompress}")));
        sub_opts.cache_dir = Some(root.join(format!("cache-extra-{keep_precompress}")));
        sub_opts.precompress = true;

        let mut with_chunk = BundleInput::js_only(second_js.clone());
        with_chunk.chunks.push(helper_js.clone());
        let before = pack_web_bundle(&with_chunk, &sub_opts).expect("with chunk");
        let helper_path = before.manifest.chunks[0].path.clone();
        let exact_helper = exact_dir.join("helper.js");
        fs::write(
            &exact_helper,
            fs::read(sub_opts.out_dir.join(&helper_path)).expect("emitted helper"),
        )
        .expect("write exact helper");

        sub_opts.precompress = keep_precompress;
        let mut with_extra = BundleInput::js_only(second_js.clone());
        with_extra.extra_assets.push(ExtraAssetInput {
            logical_path: "vendor/helper.js".to_owned(),
            source_path: exact_helper,
        });
        let after = pack_web_bundle(&with_extra, &sub_opts).expect("with extra");
        assert_eq!(after.manifest.assets["vendor/helper.js"].path, helper_path);

        assert!(sub_opts.out_dir.join(&helper_path).is_file());
        assert_eq!(
            sub_opts.out_dir.join(format!("{helper_path}.br")).is_file(),
            keep_precompress,
            "unexpected .br sidecar state for keep_precompress={keep_precompress}"
        );
        assert_eq!(
            sub_opts.out_dir.join(format!("{helper_path}.gz")).is_file(),
            keep_precompress,
            "unexpected .gz sidecar state for keep_precompress={keep_precompress}"
        );
    }
}

#[test]
fn files_of_strict_budget_failures_are_tracked_so_the_next_passing_build_leaves_no_orphans() {
    // Subcase A: passing v1 -> failing strict-budget v2 -> passing v3 leaves zero v1/v2 orphans.
    {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path();
        let mut opts = PackOptions::dev(root.join("dist"));
        opts.cache_dir = Some(root.join("cache"));
        opts.precompress = true;

        let mut graph = Graph::default();
        let _v1 = bundle(root, &graph.wasm(), &opts);

        graph.core += 1;
        graph.routes[0].2 += 50;
        let mut strict_opts = opts.clone();
        strict_opts.brotli_budget_bytes = Some(1);
        strict_opts.strict_budget = true;
        let js = root.join("app.js");
        let wasm_path = root.join("app_bg.wasm");
        write_wasm_loader_js(&js, "app_bg.wasm");
        fs::write(&wasm_path, graph.wasm()).expect("write v2");
        let err = pack_web_bundle(
            &BundleInput::single_wasm_bindgen(js, wasm_path),
            &strict_opts,
        )
        .expect_err("strict budget must fail");
        assert!(matches!(err, PackError::Budget(_)));

        graph.core += 1;
        graph.routes[0].2 += 50;
        let v3_wasm = graph.wasm();
        let _v3 = bundle(root, &v3_wasm, &opts);

        let cold = tempfile::tempdir().expect("cold");
        let cold_opts = PackOptions {
            out_dir: cold.path().to_path_buf(),
            cache_dir: None,
            ..opts.clone()
        };
        let _ = bundle(root, &v3_wasm, &cold_opts);
        assert_eq!(tree(&opts.out_dir), tree(cold.path()));
    }

    // Subcase B: first-ever build fails strict budget -> second passing build prunes failed outputs.
    {
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path();
        let mut opts = PackOptions::dev(root.join("dist"));
        opts.cache_dir = Some(root.join("cache"));
        opts.precompress = true;

        let mut graph = Graph::default();
        let mut strict_opts = opts.clone();
        strict_opts.brotli_budget_bytes = Some(1);
        strict_opts.strict_budget = true;
        let js = root.join("app.js");
        let wasm_path = root.join("app_bg.wasm");
        write_wasm_loader_js(&js, "app_bg.wasm");
        fs::write(&wasm_path, graph.wasm()).expect("write v1");
        let err = pack_web_bundle(
            &BundleInput::single_wasm_bindgen(js, wasm_path),
            &strict_opts,
        )
        .expect_err("initial strict budget must fail");
        assert!(matches!(err, PackError::Budget(_)));

        graph.core += 1;
        let v2_wasm = graph.wasm();
        let _v2 = bundle(root, &v2_wasm, &opts);

        let cold = tempfile::tempdir().expect("cold");
        let cold_opts = PackOptions {
            out_dir: cold.path().to_path_buf(),
            cache_dir: None,
            ..opts.clone()
        };
        let _ = bundle(root, &v2_wasm, &cold_opts);
        assert_eq!(tree(&opts.out_dir), tree(cold.path()));
    }
}

#[test]
fn reconcile_skips_directory_collision_and_clear_split_cache_ignores_non_dir_or_symlink() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let cache = root.join("cache");
    let mut opts = PackOptions::dev(root.join("dist"));
    opts.cache_dir = Some(cache.clone());
    opts.precompress = true;

    let mut graph = Graph::default();
    let p1 = bundle(root, &graph.wasm(), &opts);
    let old_chunk = opts.out_dir.join(&p1.manifest.wasm_chunks["a"].path);
    fs::remove_file(&old_chunk).expect("remove old chunk file");
    fs::create_dir(&old_chunk).expect("replace with dir");
    let sentinel = old_chunk.join("keep.txt");
    fs::write(&sentinel, b"dir-sentinel").expect("sentinel");

    // Build 2 changes route `a`: reconcile must skip the directory instead of failing EISDIR.
    graph.routes[0].2 += 100;
    let _p2 = bundle(root, &graph.wasm(), &opts);
    assert!(old_chunk.is_dir());
    assert_eq!(fs::read(&sentinel).expect("sentinel intact"), b"dir-sentinel");
    assert!(!opts
        .out_dir
        .join(format!("{}.br", p1.manifest.wasm_chunks["a"].path))
        .exists());

    // Locate the split cache slot and replace it with a regular file; disabling split must not fail.
    let split_root = cache.join("wasm-split");
    let slots = dir_entries(&split_root);
    assert_eq!(slots.len(), 1);
    let slot = slots[0].clone();
    fs::remove_dir_all(&slot).expect("remove slot dir");
    fs::write(&slot, b"not-a-directory").expect("regular file at split slot");

    opts.enable_wasm_split = false;
    let _p3 = bundle(root, &graph.wasm(), &opts);
    assert_eq!(fs::read(&slot).expect("regular file untouched"), b"not-a-directory");

    // On Unix, a symlink at the split cache slot must NOT be followed into external directories.
    #[cfg(unix)]
    {
        fs::remove_file(&slot).expect("remove file");
        let outside = root.join("outside-dir");
        fs::create_dir_all(&outside).expect("outside dir");
        let precious = outside.join("chunk_precious.wasm");
        fs::write(&precious, b"do-not-delete").expect("precious");
        std::os::unix::fs::symlink(&outside, &slot).expect("symlink slot");

        let _p4 = bundle(root, &graph.wasm(), &opts);
        assert_eq!(fs::read(&precious).expect("precious intact"), b"do-not-delete");
        assert!(!outside.join("index.json").exists());
    }
}
