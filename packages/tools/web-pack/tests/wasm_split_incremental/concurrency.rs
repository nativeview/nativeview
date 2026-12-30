//! Overlapping builds that share one publish scope, one output directory, or one split slot.

use std::fs;
use std::path::Path;
use std::sync::Barrier;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use nativeview_web_delivery::manifest::ASSET_MANIFEST_FILENAME;
use nativeview_web_pack::PackOptions;
use nativeview_web_pack::wasm_split::{
    SplitOptions, split_wasm_module_incremental, split_wasm_module_with_options,
};

use super::support::{Graph, Tree, assert_same, bundle, dir_entries, tree};

const THREADS: usize = 24;
const ROUNDS: usize = 12;

/// Modules that differ in route count, sharing and code, so every build replaces and removes
/// files that another build just wrote.
fn variants() -> Vec<Vec<u8>> {
    let base = Graph::default();
    let mut edited = base.clone();
    edited.routes[0].2 += 500;
    edited.left += 7;
    let mut fewer = base.clone();
    fewer.routes.truncate(2);
    let mut renamed = base.clone();
    renamed.routes[3].0 = "renamed".into();
    renamed.routes[1].1 = 2;
    [base, edited, fewer, renamed].map(|g| g.wasm()).into()
}

fn cold(root: &Path, wasm: &[u8], opts: &PackOptions) -> Tree {
    let dir = tempfile::tempdir_in(root).expect("cold");
    let opts = PackOptions {
        out_dir: dir.path().join("dist"),
        cache_dir: None,
        cache_scope: None,
        ..opts.clone()
    };
    bundle(dir.path(), wasm, &opts);
    tree(&opts.out_dir)
}

/// Runs `job(sequence)` on every thread at once, [`ROUNDS`] times each.
fn hammer(job: impl Fn(usize) + Sync) {
    let (next, start) = (AtomicUsize::new(0), Barrier::new(THREADS));
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                start.wait();
                for _ in 0..ROUNDS {
                    job(next.fetch_add(1, Ordering::Relaxed));
                }
            });
        }
    });
}

#[test]
fn packs_sharing_a_publish_scope_never_fail_and_match_cold_builds() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let mut base = PackOptions::dev(root.join("unused"));
    base.cache_dir = Some(root.join("cache"));
    base.cache_scope = Some("/stable/dist/pwa".to_owned());
    let variants = variants();
    let expected: Vec<_> = variants.iter().map(|wasm| cold(root, wasm, &base)).collect();

    hammer(|seq| {
        let stage = root.join(format!("stage-{seq}"));
        fs::create_dir_all(&stage).expect("stage");
        let opts = PackOptions {
            out_dir: stage.join("dist"),
            ..base.clone()
        };
        let which = seq % variants.len();
        bundle(&stage, &variants[which], &opts);
        assert_same(&tree(&opts.out_dir), &expected[which]);
    });
    assert_eq!(dir_entries(&root.join("cache/wasm-split")).len(), 1);
    assert_eq!(dir_entries(&root.join("cache/split-outputs")).len(), 1);
}

#[test]
fn packs_into_one_directory_leave_exactly_the_files_of_the_last_build() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let mut opts = PackOptions::dev(root.join("dist"));
    opts.cache_dir = Some(root.join("cache"));
    let variants = variants();
    let expected: Vec<_> = variants.iter().map(|wasm| cold(root, wasm, &opts)).collect();

    hammer(|seq| {
        let source = root.join(format!("source-{seq}"));
        fs::create_dir_all(&source).expect("source");
        bundle(&source, &variants[seq % variants.len()], &opts);
    });

    let actual = tree(&opts.out_dir);
    let manifest = Path::new(ASSET_MANIFEST_FILENAME);
    let last = expected
        .iter()
        .find(|files| files[manifest] == actual[manifest])
        .expect("the manifest of one complete build");
    assert_same(&actual, last);
}

#[test]
fn writers_of_one_split_slot_always_return_validated_modules() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let slot = tmp.path().join("slot");
    let options = SplitOptions::default();
    let variants = variants();
    let expected: Vec<_> = variants
        .iter()
        .map(|wasm| split_wasm_module_with_options(wasm, &options).expect("cold"))
        .collect();

    hammer(|seq| {
        let which = seq % variants.len();
        let (split, delta) = split_wasm_module_incremental(&variants[which], &options, &slot)
            .expect("a racing cache writer must not fail the split");
        assert_eq!(delta.cache_error, None);
        assert!(split == expected[which], "variant {which} differs from a cold split");
    });
    for path in dir_entries(&slot) {
        assert!(!path.to_string_lossy().contains(".tmp-"), "{}", path.display());
    }
}
