//! Split-cache parity with the uncached splitter and the files consumed by the JS loader.
#![cfg(feature = "bundle")]

mod concurrency;
mod damaged_cache;
mod isolation;
mod ownership;
mod reconcile;
mod support;

use std::fs;
use std::path::Path;

use nativeview_web_pack::PackOptions;
use nativeview_web_pack::wasm_split::{
    SplitOptions, split_wasm_module_incremental, split_wasm_module_with_options,
};

use support::{Graph, backdate, bundle, files, mtimes, parity, tree};

#[test]
fn unchanged_pack_preserves_every_mtime_including_manifest_loader_and_sidecars() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cache = tmp.path().join("cache");
    let mut opts = PackOptions::dev(tmp.path().join("dist"));
    opts.cache_dir = Some(cache.clone());
    opts.precompress = true;
    opts.emit_sri = true;
    let wasm = Graph::default().wasm();
    let first = bundle(tmp.path(), &wasm, &opts);
    let output_times = backdate(&opts.out_dir);
    let cache_times = backdate(&cache);
    let second = bundle(tmp.path(), &wasm, &opts);
    assert_eq!(first.manifest, second.manifest);
    assert_eq!(output_times, mtimes(&opts.out_dir));
    assert_eq!(cache_times, mtimes(&cache));
}

#[test]
fn selective_emission_cascades_through_content_named_imports_only() {
    let cache = tempfile::tempdir().expect("cache");
    let mut graph = Graph::default();
    let split = |graph: &Graph| parity(cache.path(), graph, &SplitOptions::default());
    assert_eq!(split(&graph).emitted.len(), 8);
    let stamp = backdate(cache.path());
    assert_eq!(split(&graph).reused.len(), 8);
    assert_eq!(stamp, mtimes(cache.path()));

    graph.routes[0].2 += 1000; // also shift all later body offsets
    let edit = split(&graph);
    assert_eq!(edit.emitted, ["chunk_a.wasm".to_owned()].into());
    for name in edit.reused {
        let path = cache.path().join(name);
        assert_eq!(
            stamp[&path],
            path.metadata().expect("meta").modified().expect("mtime")
        );
    }
    graph.left += 1;
    let left = split(&graph);
    assert_eq!(left.emitted.len(), 3); // left helper + a, b
    assert_eq!(left.removed.len(), 1);
    assert!(left.emitted.contains("chunk_a.wasm") && left.emitted.contains("chunk_b.wasm"));
    graph.base += 10;
    let base = split(&graph);
    assert_eq!(
        base.reused,
        ["primary.wasm".to_owned(), "chunk_d.wasm".to_owned()].into()
    );
    assert_eq!(base.removed.len(), 3);
    graph.core += 1;
    assert_eq!(split(&graph).emitted, ["primary.wasm".to_owned()].into());
    graph.pages += 1;
    assert_eq!(
        split(&graph).emitted,
        ["primary.wasm".to_owned(), "chunk_d.wasm".to_owned()].into()
    );
    graph.table += 5;
    assert_eq!(split(&graph).emitted.len(), 8);
    graph.extra_type = true;
    assert_eq!(split(&graph).emitted.len(), 8);
    graph.imported = true;
    assert!(split(&graph).emitted.contains("chunk_d.wasm"));
}

#[test]
fn promotion_demotion_thresholds_rename_and_last_route_removal_match_cold() {
    let cache = tempfile::tempdir().expect("cache");
    let mut graph = Graph::default();
    let split = |graph: &Graph, opts| parity(cache.path(), graph, &opts);
    let defaults = SplitOptions::default();
    let full = |graph: &Graph| split(graph, SplitOptions::default());
    full(&graph);
    graph.routes[1].1 = 2; // left goes exclusive, remaining shared group IDs stay stable
    let demotion = full(&graph);
    assert_eq!(
        demotion.emitted,
        ["chunk_a.wasm".to_owned(), "chunk_b.wasm".to_owned()].into()
    );
    assert_eq!(demotion.removed.len(), 1);
    graph.routes[1].1 = 3;
    let promotion = full(&graph);
    assert_eq!(promotion.emitted.len(), 3);
    assert!(promotion.reused.contains("chunk_c.wasm"));
    for opts in [
        SplitOptions {
            min_shared_routes: 3,
            ..defaults
        },
        SplitOptions {
            max_shared_chunks: 0,
            ..defaults
        },
        SplitOptions {
            min_shared_bytes: usize::MAX,
            ..defaults
        },
        SplitOptions {
            max_shared_chunks: 1,
            ..defaults
        },
        defaults,
    ] {
        split(&graph, opts);
    }
    graph.routes[3].0 = "z".into();
    let rename = full(&graph);
    assert!(rename.removed.contains("chunk_d.wasm"));
    assert!(!cache.path().join("chunk_d.wasm").exists());
    graph.routes.push(("aa".into(), 1, 5));
    full(&graph);
    while !graph.routes.is_empty() {
        let (id, ..) = graph.routes.remove(0);
        let gone = full(&graph);
        assert!(gone.removed.contains(&format!("chunk_{id}.wasm")));
    }
    assert!(
        files(cache.path())
            .iter()
            .all(|p| p.extension().is_none_or(|x| x != "wasm"))
    );
}

#[test]
fn damaged_or_incomplete_state_never_returns_unverified_modules() {
    let tmp = tempfile::tempdir().expect("cache");
    let root = tmp.path().join("cache");
    let split = || parity(&root, &Graph::default(), &SplitOptions::default());
    split();
    let outside = tmp.path().join("chunk_precious.wasm");
    fs::write(&outside, b"preserve").expect("outside");
    let index = root.join("index.json");
    for invalid in [
        b"".as_slice(),
        b"{",
        br#"{"encoder":123,"modules":{}}"#,
        b"null",
    ] {
        fs::write(&index, invalid).expect("corrupt index");
        assert_eq!(split().emitted.len(), 8);
        assert_eq!(split().reused.len(), 8);
    }
    let raw = fs::read_to_string(&index).expect("read index");
    fs::write(
        &index,
        raw.replace("chunk_a.wasm", "../chunk_precious.wasm"),
    )
    .expect("rewrite index");
    split();
    assert_eq!(fs::read(&outside).expect("read outside"), b"preserve");
    let shared = files(&root)
        .into_iter()
        .find(|p| {
            p.file_name()
                .expect("name")
                .to_string_lossy()
                .starts_with("shared_")
        })
        .expect("shared module");
    for path in [root.join("primary.wasm"), root.join("chunk_b.wasm"), shared] {
        let original = fs::read(&path).expect("read module");
        let mut tampered = original.clone();
        let last = tampered.last_mut().expect("non-empty module");
        *last ^= 1;
        for corrupt in [Some(tampered), Some(original[..5].to_vec()), None] {
            match corrupt {
                Some(bytes) => fs::write(&path, bytes).expect("write corrupt"),
                None => fs::remove_file(&path).expect("remove module"),
            }
            let delta = split();
            assert_eq!(
                delta.emitted,
                [path
                    .file_name()
                    .expect("name")
                    .to_str()
                    .expect("utf8")
                    .to_owned()]
                .into()
            );
            assert_eq!(fs::read(&path).expect("restored"), original);
        }
    }
    assert!(files(&root).iter().all(|path| {
        !path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .contains(".tmp")
    }));
}

#[test]
fn packed_mutations_prune_only_owned_outputs_and_execute_in_node() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let mut opts = PackOptions::dev(root.join("dist"));
    opts.cache_dir = Some(root.join("cache"));
    opts.precompress = true;
    opts.emit_sri = true;
    let mut graph = Graph::default();
    let check = |graph: &Graph| {
        let bytes = graph.wasm();
        let packed = bundle(root, &bytes, &opts);
        let cold = tempfile::tempdir().expect("cold tempdir");
        let cold_opts = PackOptions {
            out_dir: cold.path().into(),
            cache_dir: None,
            ..opts.clone()
        };
        let expected = bundle(root, &bytes, &cold_opts);
        assert_eq!(packed.manifest, expected.manifest);
        let mut actual = tree(&opts.out_dir);
        actual.remove(Path::new("assets/chunk_manual.0123456789ab.wasm"));
        let expected_files = tree(cold.path());
        assert_eq!(
            actual.keys().collect::<Vec<_>>(),
            expected_files.keys().collect::<Vec<_>>()
        );
        for (path, bytes) in expected_files {
            assert!(
                actual[&path] == bytes,
                "packed bytes differ for {}",
                path.display()
            );
        }
        packed
    };
    let first = check(&graph);
    let unrelated = opts.out_dir.join("assets/chunk_manual.0123456789ab.wasm");
    fs::write(&unrelated, b"manual").expect("unrelated");
    let old = backdate(&opts.out_dir);
    graph.routes[0].2 = 9;
    let edited = check(&graph);
    assert_eq!(edited.cache_stats.split_hits, 7);
    assert_eq!(edited.cache_stats.split_misses, 1);
    let new = mtimes(&opts.out_dir);
    for (id, rec) in first.manifest.wasm_chunks {
        if id != "a" {
            let path = opts.out_dir.join(rec.path);
            assert_eq!(old[&path], new[&path]);
        }
    }
    // A published file can be lost independently of the raw split cache.
    let route = opts.out_dir.join(&edited.manifest.wasm_chunks["b"].path);
    fs::write(&route, b"truncated").expect("truncate");
    assert_eq!(check(&graph).cache_stats.split_misses, 0);
    graph.routes[1].1 = 2;
    check(&graph);
    graph.routes[1].1 = 3;
    graph.left = 111;
    graph.routes[3].0 = "renamed".into();
    let packed = check(&graph);
    let node = std::process::Command::new("node")
        .args([
            "--input-type=module",
            "-e",
            r#"
import {readFileSync} from "node:fs";
import {pathToFileURL} from "node:url";
globalThis.fetch = async (url) => new Response(readFileSync(url),
    {headers: {"content-type": "application/wasm"}});
const {default: init} = await import(pathToFileURL(process.argv[1]));
const primary = await init();
const routes = ["a","b","c","renamed"];
await Promise.all(routes.map(id => globalThis.__nvHost.loadChunk(id)));
console.log(JSON.stringify(routes.map(id => primary["__nv_split_" + id]())));
"#,
        ])
        .arg(opts.out_dir.join(packed.manifest.entry.path))
        .output()
        .expect("Node.js");
    assert!(
        node.status.success(),
        "{}",
        String::from_utf8_lossy(&node.stderr)
    );
    assert_eq!(
        serde_json::from_slice::<Vec<i32>>(&node.stdout).expect("json"),
        [135, 338, 218, 10]
    );
    graph.routes.clear();
    check(&graph);
    assert_eq!(fs::read(unrelated).expect("unrelated intact"), b"manual");
}

#[test]
fn one_route_edit_scale_reports_paired_cold_and_incremental_medians() {
    let cache = tempfile::tempdir().expect("tempdir");
    let mut graph = Graph {
        padding: 256,
        ..Graph::default()
    };
    graph.routes = (0..96)
        .map(|i| (format!("route_{i:02}"), 1 + (i % 3) as u8, i))
        .collect();
    let options = SplitOptions::default();
    let mut cold = Vec::new();
    let mut incremental = Vec::new();
    for round in 0..8 {
        graph.routes[30].2 += 1;
        let bytes = graph.wasm();
        let start = std::time::Instant::now();
        let full = split_wasm_module_with_options(&bytes, &options).expect("cold");
        let full_time = start.elapsed();
        let start = std::time::Instant::now();
        let (partial, delta) =
            split_wasm_module_incremental(&bytes, &options, cache.path()).expect("incremental");
        let partial_time = start.elapsed();
        assert_eq!(full, partial);
        if round > 0 {
            assert_eq!(delta.emitted, ["chunk_route_30.wasm".to_owned()].into());
            assert_eq!(delta.reused.len(), 99);
            cold.push(full_time);
            incremental.push(partial_time);
        }
    }
    cold.sort();
    incremental.sort();
    eprintln!(
        "96 routes, one edit, 7 pairs: cold {:?}, incremental {:?}, speedup {:.2}x",
        cold[3],
        incremental[3],
        cold[3].as_secs_f64() / incremental[3].as_secs_f64()
    );
}

#[test]
fn failed_validation_or_publish_does_not_poison_a_previous_build() {
    let cache = tempfile::tempdir().expect("cache");
    let opts = SplitOptions::default();
    let mut graph = Graph::default();
    let root = cache.path();
    parity(root, &graph, &opts);
    let stamp = backdate(root);
    graph.core += 1;
    let mut broken = graph.wasm();
    // In the last route, replace i32.add with i64.add. The opcode parses, but validation
    // fails after the modified primary has already encoded successfully.
    let last = broken.len() - 2;
    assert_eq!(broken[last], 0x6a);
    broken[last] = 0x7c;
    assert!(matches!(
        split_wasm_module_incremental(&broken, &opts, root),
        Err(nativeview_web_pack::wasm_split::SplitError::Validation { .. })
    ));
    assert_eq!(stamp, mtimes(root));
    assert_eq!(parity(root, &Graph::default(), &opts).reused.len(), 8);

    // Without a place for the snapshot, the modules are still returned and the reason is reported.
    let blocked = root.join("index.json/slot");
    let (split, delta) =
        split_wasm_module_incremental(&graph.wasm(), &opts, &blocked).expect("uncached split");
    assert_eq!(split, split_wasm_module_with_options(&graph.wasm(), &opts).expect("cold"));
    assert_eq!(delta.emitted.len(), 8);
    let error = delta.cache_error.expect("reason");
    assert!(error.contains("index.json"), "{error}");
    assert_eq!(stamp, mtimes(root));
}

#[cfg(unix)]
#[test]
fn symlink_in_a_cache_slot_is_replaced_without_modifying_its_target() {
    let tmp = tempfile::tempdir().expect("cache");
    let dir = tmp.path().join("split");
    let graph = Graph::default();
    let opts = SplitOptions::default();
    parity(&dir, &graph, &opts);
    let route = dir.join("chunk_b.wasm");
    let target = tmp.path().join("precious");
    fs::rename(&route, &target).expect("move");
    let bytes = fs::read(&target).expect("read");
    std::os::unix::fs::symlink(&target, &route).expect("link");
    assert_eq!(
        parity(&dir, &graph, &opts).emitted,
        ["chunk_b.wasm".to_owned()].into()
    );
    assert!(!route.is_symlink());
    assert_eq!(fs::read(target).expect("outside"), bytes);
}

#[test]
fn split_disable_and_reenable_without_a_public_manifest_prunes_sidecars() {
    let tmp = tempfile::tempdir().expect("cache");
    let mut opts = PackOptions::dev(tmp.path().join("dist"));
    opts.cache_dir = Some(tmp.path().join("cache"));
    opts.write_manifest = false;
    opts.assets_subdir.clear();
    let wasm = Graph::default().wasm();
    for (enabled, compress) in [(true, true), (true, false), (false, true), (true, false)] {
        opts.enable_wasm_split = enabled;
        opts.precompress = compress;
        let result = bundle(tmp.path(), &wasm, &opts);
        let expected = 2 + result.manifest.wasm_chunks.len();
        assert_eq!(
            files(&opts.out_dir).len(),
            if compress { expected * 3 } else { expected }
        );
        assert_eq!(result.manifest.wasm_chunks.is_empty(), !enabled);
    }
}
