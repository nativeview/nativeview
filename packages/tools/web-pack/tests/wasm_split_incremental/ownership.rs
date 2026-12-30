//! Which files a build may delete: those of its own bundle that a newer successful build replaced.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_web_pack::hosting::HostingAdapter;
use nativeview_web_pack::image_pipeline::{ImageSourceInput, RgbaFrame, encode_png};
use nativeview_web_pack::{
    BundleInput, ExtraAssetInput, PackError, PackOptions, PackResult, pack_web_bundle,
};

use super::support::{Graph, Tree, assert_same, bundle, dir_entries, tree, write_wasm_loader_js};

fn options(root: &Path) -> PackOptions {
    let mut opts = PackOptions::dev(root.join("dist"));
    opts.cache_dir = Some(root.join("cache"));
    opts.precompress = true;
    opts
}

/// `<stem>.js` + `<stem>_bg.wasm` for `graph`.
fn wasm_bundle(root: &Path, stem: &str, graph: &Graph) -> BundleInput {
    let (js, wasm) = (root.join(format!("{stem}.js")), root.join(format!("{stem}_bg.wasm")));
    write_wasm_loader_js(&js, &format!("{stem}_bg.wasm"));
    fs::write(&wasm, graph.wasm()).expect("wasm");
    BundleInput::single_wasm_bindgen(js, wasm)
}

fn cold(input: &BundleInput, opts: &PackOptions) -> Tree {
    let dir = tempfile::tempdir().expect("cold");
    let opts = PackOptions {
        out_dir: dir.path().to_path_buf(),
        cache_dir: None,
        ..opts.clone()
    };
    pack_web_bundle(input, &opts).expect("cold pack");
    tree(dir.path())
}

fn assert_contains(actual: &Tree, expected: &Tree) {
    for (path, bytes) in expected {
        assert!(actual.get(path) == Some(bytes), "{} was lost", path.display());
    }
}

fn extra(root: &Path, name: &str, content: &str) -> ExtraAssetInput {
    let source_path = root.join(name);
    fs::write(&source_path, content).expect("extra asset");
    ExtraAssetInput { logical_path: name.to_owned(), source_path }
}

fn png(root: &Path, name: &str, seed: u32) -> ImageSourceInput {
    let rgba = (0..16 * 8 * 4u32).map(|i| (i * seed) as u8 | 1).collect();
    let source_path = root.join(name);
    fs::write(&source_path, encode_png(&RgbaFrame { width: 16, height: 8, rgba }).expect("png"))
        .expect("image");
    ImageSourceInput { logical_path: name.to_owned(), source_path }
}

#[test]
fn a_failed_strict_budget_keeps_the_previous_build_and_the_next_build_cleans_up() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let mut opts = options(root);
    opts.hosting_adapter = Some(HostingAdapter::Cloudflare);
    opts.dictionary_history_dir = Some(root.join("history"));
    let mut graph = Graph::default();
    let first = pack_web_bundle(&wasm_bundle(root, "app", &graph), &opts).expect("build 1");
    let live = tree(&opts.out_dir);
    let history = tree(&root.join("history"));
    for path in [&first.manifest.entry.path, &first.manifest.wasm.as_ref().expect("wasm").path]
        .into_iter()
        .chain(first.manifest.wasm_chunks.values().map(|chunk| &chunk.path))
    {
        assert!(live.contains_key(Path::new(path)));
    }

    let strict = PackOptions {
        brotli_budget_bytes: Some(1),
        strict_budget: true,
        ..opts.clone()
    };
    for _ in 0..2 {
        graph.core += 1;
        graph.base += 3;
        graph.routes[0].2 += 50;
        let err = pack_web_bundle(&wasm_bundle(root, "app", &graph), &strict).expect_err("budget");
        assert!(matches!(err, PackError::Budget(_)));
        // Including `assets.manifest.json` and `_headers`, which name the files of build 1.
        assert_contains(&tree(&opts.out_dir), &live);
        // A module that never shipped is no dictionary for later builds.
        assert_same(&tree(&root.join("history")), &history);
    }
    assert!(tree(&opts.out_dir).len() > live.len(), "the failed builds left files to clean up");

    graph.core += 1;
    graph.base += 3;
    let input = wasm_bundle(root, "app", &graph);
    let last = pack_web_bundle(&input, &opts).expect("build 3");
    let mut actual = tree(&opts.out_dir);
    assert_eq!(last.manifest.dictionaries.len(), 1, "a delta against build 1");
    let delta = PathBuf::from(&last.manifest.dictionaries[0].dcb_path);
    assert!(actual.remove(&delta).is_some());
    let mut expected = cold(&input, &PackOptions { dictionary_history_dir: None, ..opts.clone() });
    for files in [&mut actual, &mut expected] {
        files.remove(Path::new("assets.manifest.json")); // lists the delta
        files.remove(Path::new("_headers"));
    }
    assert_same(&actual, &expected);
}

#[test]
fn a_build_that_fails_halfway_keeps_the_previous_build_and_leaves_no_orphans() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let opts = options(root);
    let mut graph = Graph::default();
    pack_web_bundle(&wasm_bundle(root, "app", &graph), &opts).expect("build 1");
    let live = tree(&opts.out_dir);

    graph.core += 1;
    graph.routes[0].2 += 50;
    let mut broken = wasm_bundle(root, "app", &graph);
    broken.extra_assets.push(extra(root, "ok.css", "a{}"));
    broken.extra_assets.push(ExtraAssetInput {
        logical_path: "missing.css".to_owned(),
        source_path: root.join("missing.css"),
    });
    pack_web_bundle(&broken, &opts).expect_err("missing source");
    let after = tree(&opts.out_dir);
    assert_contains(&after, &live);
    assert!(after.keys().any(|path| path.to_string_lossy().contains("ok.")));

    graph.core += 1;
    let input = wasm_bundle(root, "app", &graph);
    pack_web_bundle(&input, &opts).expect("build 3");
    assert_same(&tree(&opts.out_dir), &cold(&input, &opts));
}

/// Kills the packing process while `wasm-opt` runs on the third module.
#[cfg(unix)]
#[test]
fn files_of_a_killed_build_are_pruned_by_the_next_one() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::process::Command;

    const CHILD_ROOT: &str = "NV_TEST_KILLED_PACK_ROOT";
    let with_wasm_opt = |root: &Path, script: &str| {
        let mut opts = options(root);
        opts.wasm_opt.run_wasm_opt = true;
        opts.wasm_opt.strict_tools = true;
        opts.wasm_opt.wasm_opt_bin = Some(root.join(script).to_string_lossy().into_owned());
        opts
    };
    if let Some(root) = std::env::var_os(CHILD_ROOT).map(PathBuf::from) {
        // Another table size gives every module new bytes, so none comes from the cache.
        let graph = Graph { table: 9, ..Graph::default() };
        let _ = pack_web_bundle(&wasm_bundle(&root, "app", &graph), &with_wasm_opt(&root, "kill.sh"));
        unreachable!("kill.sh ends this process");
    }

    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let copy = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "wasm-opt version 1-test"; exit 0; fi
for arg in "$@"; do
  if [ "$previous" = "-o" ]; then out="$arg"; else case "$arg" in -*) ;; *) src="$arg" ;; esac; fi
  previous="$arg"
done
cp "$src" "$out"
"#;
    let kill = format!(
        "{copy}echo run >> '{0}/runs'\n[ \"$(wc -l < '{0}/runs')\" -lt 3 ] || kill -9 $PPID\n",
        root.display()
    );
    for (name, script) in [("copy.sh", copy), ("kill.sh", kill.as_str())] {
        fs::write(root.join(name), script).expect("script");
        fs::set_permissions(root.join(name), fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let opts = with_wasm_opt(root, "copy.sh");
    pack_web_bundle(&wasm_bundle(root, "app", &Graph::default()), &opts).expect("build 1");
    let live = tree(&opts.out_dir);

    let child = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", "ownership::files_of_a_killed_build_are_pruned_by_the_next_one"])
        .env(CHILD_ROOT, root)
        .output()
        .expect("child");
    assert_eq!(child.status.code(), None, "expected a signal: {child:?}");
    let after = tree(&opts.out_dir);
    assert_contains(&after, &live);
    assert!(after.len() > live.len(), "the killed build must have written something");

    let input = wasm_bundle(root, "app", &Graph { core: 7, ..Graph::default() });
    pack_web_bundle(&input, &opts).expect("build 3");
    assert_same(&tree(&opts.out_dir), &cold(&input, &opts));
}

#[test]
fn two_bundles_in_one_directory_never_delete_each_others_files() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let opts = PackOptions { write_manifest: false, ..options(root) };
    // Both bundles contain the same `common.<hash>.js` and, at first, the same split modules.
    let common = root.join("common.js");
    fs::write(&common, "export const common = 1;\n").expect("common");
    let pack = |stem: &str, graph: &Graph, common_chunk: bool| {
        let mut input = wasm_bundle(root, stem, graph);
        if common_chunk {
            input.chunks.push(common.clone());
        }
        pack_web_bundle(&input, &opts).expect("pack");
        cold(&input, &opts)
    };
    let union = |a: &Tree, b: &Tree| a.iter().chain(b).map(|(k, v)| (k.clone(), v.clone())).collect::<Tree>();

    let (mut alpha, mut beta) = (Graph::default(), Graph::default());
    let mut alpha_files = pack("alpha", &alpha, true);
    let mut beta_files = pack("beta", &beta, true);
    assert_same(&tree(&opts.out_dir), &union(&alpha_files, &beta_files));
    for round in 0..3 {
        alpha.core += 1;
        alpha.routes[round].2 += 100;
        alpha_files = pack("alpha", &alpha, false);
        assert_same(&tree(&opts.out_dir), &union(&alpha_files, &beta_files));
        beta.left += 1;
        beta.routes[3 - round].2 += 200;
        beta_files = pack("beta", &beta, round == 0);
        assert_same(&tree(&opts.out_dir), &union(&alpha_files, &beta_files));
    }
    assert_eq!(dir_entries(&root.join("cache/split-outputs")).len(), 1);
}

#[test]
fn replaced_and_removed_extra_assets_and_images_are_pruned() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let mut opts = options(root);
    opts.images.cwebp_bin = Some(String::new());
    opts.images.avifenc_bin = Some(String::new());
    let entry = root.join("app.js");
    fs::write(&entry, "export const app = 1;\n").expect("entry");
    let foreign = [
        "assets/theme.0123456789ab.css",
        "assets/logo.0123456789ab",
        "assets/readme.txt",
    ];
    let pack = |extra_assets: Vec<ExtraAssetInput>, images: Vec<ImageSourceInput>| -> PackResult {
        let mut input = BundleInput::js_only(entry.clone());
        input.extra_assets = extra_assets;
        input.images = images;
        let packed = pack_web_bundle(&input, &opts).expect("pack");
        let mut actual = tree(&opts.out_dir);
        for name in foreign {
            actual.remove(Path::new(name));
        }
        assert_same(&actual, &cold(&input, &opts));
        packed
    };

    pack(
        vec![
            extra(root, "theme.css", "a{color:red}"),
            extra(root, "LICENSE", "MIT"),
            extra(root, "data.tar.json", "[1]"),
        ],
        vec![png(root, "hero.png", 7)],
    );
    for name in foreign {
        fs::write(opts.out_dir.join(name), b"not ours").expect("foreign");
    }
    pack(
        vec![extra(root, "theme.css", "a{color:blue}"), extra(root, "LICENSE", "Apache")],
        vec![png(root, "hero.png", 11)],
    );
    pack(vec![extra(root, "LICENSE", "Apache")], Vec::new());
    pack(Vec::new(), Vec::new());
    for name in foreign {
        assert_eq!(fs::read(opts.out_dir.join(name)).expect("foreign"), b"not ours");
    }
}

/// On macOS and Windows both names are the same file.
#[test]
fn renaming_only_the_letter_case_of_an_asset_keeps_its_file() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let opts = options(root);
    let entry = root.join("app.js");
    fs::write(&entry, "export const app = 1;\n").expect("entry");
    for (dir, name) in [("one", "Theme.css"), ("two", "theme.css")] {
        fs::create_dir(root.join(dir)).expect("source");
        let mut input = BundleInput::js_only(entry.clone());
        input.extra_assets.push(extra(&root.join(dir), name, "a{color:red}"));
        let packed = pack_web_bundle(&input, &opts).expect("pack");
        let path = opts.out_dir.join(&packed.manifest.assets[name].path);
        assert_eq!(fs::read(path).expect("live asset"), b"a{color:red}");
    }
}

#[test]
fn a_split_bundle_in_the_output_root_is_tracked_like_one_in_a_subdirectory() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let mut opts = options(root);
    opts.assets_subdir.clear();
    let mut graph = Graph::default();
    bundle(root, &graph.wasm(), &opts);
    fs::write(opts.out_dir.join("index.html"), b"<html>").expect("page");
    graph.core += 1;
    bundle(root, &graph.wasm(), &opts);
    let mut actual = tree(&opts.out_dir);
    assert!(actual.remove(Path::new("index.html")).is_some());
    assert_same(&actual, &cold(&wasm_bundle(root, "app", &graph), &opts));
}
