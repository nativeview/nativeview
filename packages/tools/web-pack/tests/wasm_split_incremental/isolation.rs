//! Regression tests for shared `cache_dir` isolation across bundles and stable `cache_scope`
//! reuse across ephemeral staging directories.

use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

use nativeview_web_pack::{BundleInput, PackOptions, pack_web_bundle};

use super::support::{Graph, dir_entries, write_wasm_loader_js};

/// Builds a genuine relative path (`is_relative() == true`) from the current working directory
/// to `target` without mutating process-global CWD.
fn relative_from_cwd(target: &Path) -> PathBuf {
    let cwd = env::current_dir()
        .expect("cwd")
        .canonicalize()
        .expect("canonical cwd");
    let target = target.canonicalize().expect("canonical target");
    let cwd_comps: Vec<_> = cwd.components().collect();
    let tgt_comps: Vec<_> = target.components().collect();
    let common = cwd_comps
        .iter()
        .zip(tgt_comps.iter())
        .take_while(|(a, b)| a == b)
        .count();
    if common == 0 {
        return target;
    }
    let mut rel = PathBuf::new();
    for comp in &cwd_comps[common..] {
        if matches!(comp, Component::Normal(_)) {
            rel.push("..");
        }
    }
    for comp in &tgt_comps[common..] {
        rel.push(comp.as_os_str());
    }
    assert!(rel.is_relative(), "expected relative path: {}", rel.display());
    rel
}

#[test]
fn shared_cache_isolates_two_bundles_with_identical_relative_wasm_src() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let cache = root.join("shared-cache");
    let stage = root.join("shared-stage");
    fs::create_dir_all(&stage).expect("stage");

    let js_abs = stage.join("app.js");
    let wasm_abs = stage.join("app_bg.wasm");
    write_wasm_loader_js(&js_abs, "app_bg.wasm");

    let mut graph_a = Graph::default();
    let mut graph_b = Graph::default();
    graph_b.core += 77;
    graph_b.routes[0].2 += 500;
    graph_b.routes[1].2 += 600;

    let mut opts_a = PackOptions::dev(root.join("dist-a"));
    opts_a.cache_dir = Some(cache.clone());
    let mut opts_b = PackOptions::dev(root.join("dist-b"));
    opts_b.cache_dir = Some(cache.clone());

    // Pack Bundle A using a genuine relative `wasm_src` path.
    fs::write(&wasm_abs, graph_a.wasm()).expect("write a");
    let rel_wasm = relative_from_cwd(&wasm_abs);
    let a1 = pack_web_bundle(
        &BundleInput::single_wasm_bindgen(js_abs.clone(), rel_wasm.clone()),
        &opts_a,
    )
    .expect("pack a1");
    assert_eq!(a1.cache_stats.split_misses, 8);
    assert_eq!(a1.cache_stats.split_hits, 0);

    // Pack Bundle B using the EXACT SAME relative `wasm_src` path into a different `out_dir`.
    fs::write(&wasm_abs, graph_b.wasm()).expect("write b");
    let b1 = pack_web_bundle(
        &BundleInput::single_wasm_bindgen(js_abs.clone(), rel_wasm.clone()),
        &opts_b,
    )
    .expect("pack b1");
    assert_eq!(b1.cache_stats.split_misses, 8);
    assert_eq!(b1.cache_stats.split_hits, 0);

    // Rebuild Bundle A: its split cache MUST be completely intact (8 hits, 0 misses).
    fs::write(&wasm_abs, graph_a.wasm()).expect("write a again");
    let a2 = pack_web_bundle(
        &BundleInput::single_wasm_bindgen(js_abs.clone(), rel_wasm.clone()),
        &opts_a,
    )
    .expect("pack a2");
    assert_eq!(a2.cache_stats.split_hits, 8);
    assert_eq!(a2.cache_stats.split_misses, 0);

    // Edit one route in Bundle B -> 7 hits, 1 miss (Bundle A did not clobber Bundle B either).
    graph_b.routes[2].2 += 1;
    fs::write(&wasm_abs, graph_b.wasm()).expect("write b edited");
    let b2 = pack_web_bundle(
        &BundleInput::single_wasm_bindgen(js_abs.clone(), rel_wasm),
        &opts_b,
    )
    .expect("pack b2");
    assert_eq!(b2.cache_stats.split_hits, 7);
    assert_eq!(b2.cache_stats.split_misses, 1);

    // Edit one route in Bundle A too -> still isolated.
    graph_a.routes[3].2 += 1;
    fs::write(&wasm_abs, graph_a.wasm()).expect("write a edited");
    let a3 = pack_web_bundle(
        &BundleInput::single_wasm_bindgen(js_abs, wasm_abs),
        &opts_a,
    )
    .expect("pack a3");
    assert_eq!(a3.cache_stats.split_hits, 7);
    assert_eq!(a3.cache_stats.split_misses, 1);

    assert_eq!(dir_entries(&cache.join("wasm-split")).len(), 2);
}

#[test]
fn same_wasm_src_targeting_split_and_unsplit_out_dirs_never_wipes_other_cache() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let cache = root.join("shared-cache");
    let js = root.join("app.js");
    let wasm = root.join("app_bg.wasm");
    write_wasm_loader_js(&js, "app_bg.wasm");
    fs::write(&wasm, Graph::default().wasm()).expect("write wasm");

    let input = BundleInput::single_wasm_bindgen(js, wasm);

    let mut split_opts = PackOptions::dev(root.join("dist-split"));
    split_opts.cache_dir = Some(cache.clone());
    split_opts.enable_wasm_split = true;

    let mut unsplit_opts = PackOptions::dev(root.join("dist-unsplit"));
    unsplit_opts.cache_dir = Some(cache.clone());
    unsplit_opts.enable_wasm_split = false;

    let first = pack_web_bundle(&input, &split_opts).expect("split 1");
    assert_eq!(first.cache_stats.split_misses, 8);
    assert_eq!(first.cache_stats.split_hits, 0);

    // Packing the exact same `wasm_src` with `enable_wasm_split = false` into a different
    // `out_dir` MUST NOT clear `dist-split`'s split cache.
    let unsplit = pack_web_bundle(&input, &unsplit_opts).expect("unsplit");
    assert!(unsplit.manifest.wasm_chunks.is_empty());

    let second = pack_web_bundle(&input, &split_opts).expect("split 2");
    assert_eq!(second.cache_stats.split_hits, 8);
    assert_eq!(second.cache_stats.split_misses, 0);
}

#[test]
fn ephemeral_staging_dirs_with_stable_cache_scope_hit_cache_without_leaking_entries() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let cache = root.join("shared-cache");
    let mut graph = Graph::default();

    let pack_stage = |seq: usize, graph: &Graph, scope: &str, split_enabled: bool| {
        let bindgen_dir = root.join(format!(".bindgen.staging-1-{seq}"));
        let pwa_stage = root.join(format!(".pwa.staging-1-{seq}"));
        fs::create_dir_all(&bindgen_dir).expect("bindgen stage");
        let js = bindgen_dir.join("app.js");
        let wasm = bindgen_dir.join("app_bg.wasm");
        write_wasm_loader_js(&js, "app_bg.wasm");
        fs::write(&wasm, graph.wasm()).expect("write wasm");

        let mut opts = PackOptions::dev(pwa_stage);
        opts.cache_dir = Some(cache.clone());
        opts.cache_scope = Some(scope.to_owned());
        opts.enable_wasm_split = split_enabled;
        opts.precompress = true;
        pack_web_bundle(&BundleInput::single_wasm_bindgen(js, wasm), &opts).expect("pack stage")
    };

    // Build 1 (cold) into ephemeral stage 1.
    let r1 = pack_stage(1, &graph, "/stable/dist/pwa", true);
    assert_eq!(r1.cache_stats.split_misses, 8);
    assert_eq!(r1.cache_stats.split_hits, 0);

    // Build 2 (1 route edited) into ephemeral stage 2 -> 7 hits, 1 miss!
    graph.routes[0].2 += 100;
    let r2 = pack_stage(2, &graph, "/stable/dist/pwa", true);
    assert_eq!(r2.cache_stats.split_hits, 7);
    assert_eq!(r2.cache_stats.split_misses, 1);

    // Build 3 (unchanged) into ephemeral stage 3 -> 8 hits, 0 misses!
    let r3 = pack_stage(3, &graph, "/stable/dist/pwa", true);
    assert_eq!(r3.cache_stats.split_hits, 8);
    assert_eq!(r3.cache_stats.split_misses, 0);

    // Zero unbounded leaks in either `wasm-split/` or `split-outputs/`.
    assert_eq!(dir_entries(&cache.join("wasm-split")).len(), 1);
    assert_eq!(dir_entries(&cache.join("split-outputs")).len(), 1);

    // A second app with a different `cache_scope` (and split disabled) is isolated from the first.
    let other = pack_stage(4, &graph, "/other/dist/pwa", false);
    assert!(other.manifest.wasm_chunks.is_empty());
    let r4 = pack_stage(5, &graph, "/stable/dist/pwa", true);
    assert_eq!(r4.cache_stats.split_hits, 8);
    assert_eq!(r4.cache_stats.split_misses, 0);
    assert_eq!(dir_entries(&cache.join("wasm-split")).len(), 1);
    assert_eq!(dir_entries(&cache.join("split-outputs")).len(), 2);
}
