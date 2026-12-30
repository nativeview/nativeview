//! A damaged, redirected, outdated or unwritable cache costs time, never a build or a wrong byte.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use nativeview_web_pack::image_pipeline::{ImageSourceInput, RgbaFrame, encode_png};
use nativeview_web_pack::{BundleInput, PackOptions, PackResult, pack_web_bundle};

use super::support::{
    Graph, Tree, assert_same, bundle, dir_entries, files, tree, write_wasm_loader_js,
};

struct Fixture {
    tmp: tempfile::TempDir,
    opts: PackOptions,
    wasm: Vec<u8>,
    expected: Tree,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().expect("tempdir");
        let mut opts = PackOptions::dev(tmp.path().join("cold"));
        opts.precompress = true;
        opts.emit_sri = true;
        let wasm = Graph::default().wasm();
        bundle(tmp.path(), &wasm, &opts);
        let expected = tree(&opts.out_dir);
        opts.out_dir = tmp.path().join("dist");
        opts.cache_dir = Some(tmp.path().join("cache"));
        Self { tmp, opts, wasm, expected }
    }

    fn root(&self) -> &Path {
        self.tmp.path()
    }

    /// Packs and requires the bytes of an uncached build.
    fn pack(&self) -> PackResult {
        let packed = bundle(self.root(), &self.wasm, &self.opts);
        assert_same(&tree(&self.opts.out_dir), &self.expected);
        packed
    }

    fn slot(&self) -> PathBuf {
        let slots = dir_entries(&self.root().join("cache/wasm-split"));
        assert_eq!(slots.len(), 1);
        slots[0].clone()
    }

    /// The cache has to work again after the build that met the damage.
    fn assert_healed(&self) {
        let next = self.pack();
        assert_eq!(next.cache_stats.split_hits, 8);
        assert_eq!(next.cache_stats.split_misses, 0);
        assert_eq!(next.warnings, Vec::<String>::new());
    }
}

fn backdate(path: &Path) {
    fs::File::options()
        .write(true)
        .open(path)
        .expect("open")
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .expect("backdate");
}

#[cfg(unix)]
#[test]
fn a_symlinked_slot_is_replaced_without_touching_its_target() {
    let fixture = Fixture::new();
    fixture.pack();
    let slot = fixture.slot();
    let outside = fixture.root().join("outside");
    fs::rename(&slot, &outside).expect("move the slot away");
    fs::write(outside.join("chunk_precious.wasm"), b"do-not-delete").expect("precious");
    std::os::unix::fs::symlink(&outside, &slot).expect("link");
    let before = tree(&outside);

    let packed = fixture.pack();
    assert_eq!(packed.cache_stats.split_hits, 0, "a linked slot must not be read");
    assert_same(&tree(&outside), &before);
    assert!(slot.symlink_metadata().expect("slot").is_dir());
    fixture.assert_healed();

    fs::remove_dir_all(&slot).expect("remove slot");
    std::os::unix::fs::symlink(fixture.root().join("missing"), &slot).expect("dangling link");
    fixture.pack();
    assert!(!fixture.root().join("missing").exists());
    fixture.assert_healed();
}

#[test]
fn files_and_directories_in_the_wrong_place_are_replaced() {
    let fixture = Fixture::new();
    fixture.pack();
    let slot = fixture.slot();
    fs::remove_dir_all(&slot).expect("remove slot");
    fs::write(&slot, b"not a directory").expect("file at the slot");
    fixture.pack();
    fixture.assert_healed();

    for name in ["chunk_a.wasm", "primary.wasm", "index.json", "chunk_old.wasm"] {
        let path = slot.join(name);
        let _ = fs::remove_file(&path);
        fs::create_dir(&path).expect("directory at a cache file");
        fs::write(path.join("nested"), b"x").expect("nested");
        fixture.pack();
        fixture.assert_healed();
        assert!(!path.is_dir(), "{name} still blocks the cache");
    }
}

#[test]
fn a_cache_that_cannot_be_written_never_fails_a_build() {
    let mut fixture = Fixture::new();
    // Nothing can be created below a regular file, not even by root.
    let blocker = fixture.root().join("blocker");
    fs::write(&blocker, b"file").expect("blocker");
    fixture.opts.cache_dir = Some(blocker.join("cache"));
    let packed = fixture.pack();
    assert!(
        packed.warnings.iter().any(|w| w.contains("blocker")),
        "an unusable cache must be reported: {:?}",
        packed.warnings
    );

    let js = fixture.root().join("plain.js");
    fs::write(&js, "export const plain = 1;\n").expect("js");
    fixture.opts.out_dir = fixture.root().join("js-only");
    let packed = pack_web_bundle(&BundleInput::js_only(js), &fixture.opts).expect("JS only");
    assert!(fixture.opts.out_dir.join(&packed.manifest.entry.path).is_file());
}

#[cfg(unix)]
#[test]
fn a_read_only_cache_still_serves_hits_and_never_fails_a_build() {
    use std::os::unix::fs::PermissionsExt as _;

    fn set_mode(root: &Path, dir: u32, file: u32) {
        fs::set_permissions(root, fs::Permissions::from_mode(0o755)).expect("open");
        for path in dir_entries(root) {
            if path.is_dir() {
                set_mode(&path, dir, file);
            } else {
                fs::set_permissions(&path, fs::Permissions::from_mode(file)).expect("file");
            }
        }
        fs::set_permissions(root, fs::Permissions::from_mode(dir)).expect("directory");
    }

    for warm in [false, true] {
        let mut fixture = Fixture::new();
        let cache = fixture.root().join("cache");
        fs::create_dir(&cache).expect("cache");
        if warm {
            fixture.pack();
        }
        set_mode(&cache, 0o555, 0o444);
        let packed = fixture.pack();
        if warm {
            assert_eq!(packed.cache_stats.split_hits, 8);
        }

        // The edit makes every step want to write.
        let mut graph = Graph::default();
        graph.core += 1;
        graph.routes.pop();
        fixture.wasm = graph.wasm();
        fixture.opts.out_dir = fixture.root().join("edited");
        bundle(fixture.root(), &fixture.wasm, &fixture.opts);
        let edited = tree(&fixture.opts.out_dir);
        fixture.opts.out_dir = fixture.root().join("edited-cold");
        fixture.opts.cache_dir = None;
        bundle(fixture.root(), &fixture.wasm, &fixture.opts);
        assert_same(&edited, &tree(&fixture.opts.out_dir));

        let js = fixture.root().join("plain.js");
        fs::write(&js, "export const plain = 1;\n").expect("js");
        fixture.opts.cache_dir = Some(cache.clone());
        fixture.opts.out_dir = fixture.root().join("js-only");
        let packed = pack_web_bundle(&BundleInput::js_only(js), &fixture.opts).expect("JS only");
        assert!(fixture.opts.out_dir.join(packed.manifest.entry.path).is_file());
        set_mode(&cache, 0o755, 0o644);
    }
}

#[test]
fn damaged_compression_dictionary_and_image_entries_are_recomputed() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let root = tmp.path();
    let cache = root.join("cache");
    let js = root.join("app.js");
    let wasm = root.join("app_bg.wasm");
    write_wasm_loader_js(&js, "app_bg.wasm");
    let image = root.join("hero.png");
    let rgba = (0..16 * 8 * 4u32).map(|i| (i * 7) as u8 | 1).collect();
    let png = encode_png(&RgbaFrame { width: 16, height: 8, rgba }).expect("png");
    fs::write(&image, png).expect("image");
    let mut input = BundleInput::single_wasm_bindgen(js, wasm.clone());
    input.images.push(ImageSourceInput {
        logical_path: "hero.png".to_owned(),
        source_path: image,
    });

    let mut graph = Graph { padding: 64, ..Graph::default() };
    let history = root.join("history");
    fs::create_dir(&history).expect("history");
    fs::write(history.join("1-previous.wasm"), graph.wasm()).expect("previous build");
    graph.core += 1;
    fs::write(&wasm, graph.wasm()).expect("wasm");
    let pack = |name: &str, cached: bool| {
        let mut opts = PackOptions::dev(root.join(name));
        opts.precompress = true;
        opts.enable_wasm_split = false;
        opts.dictionary_history_dir = Some(history.clone());
        opts.cache_dir = cached.then(|| cache.clone());
        opts.images.cwebp_bin = Some(String::new());
        opts.images.avifenc_bin = Some(String::new());
        let packed = pack_web_bundle(&input, &opts).expect("pack");
        (packed, tree(&opts.out_dir))
    };
    let (cold, expected) = pack("cold", false);
    assert_eq!(cold.manifest.dictionaries.len(), 1);
    let (first, _) = pack("first", true);
    assert!(first.cache_stats.total_misses() > 0);

    let mut damaged = 0;
    for step in ["br", "gz", "dcb", "img"] {
        for entry in dir_entries(&cache.join(step)) {
            let good = fs::read(&entry).expect("entry");
            let mut flipped = good.clone();
            flipped[0] ^= 1;
            let half = good[..good.len() / 2].to_vec();
            for bad in [Vec::new(), b"garbage".to_vec(), flipped, half] {
                fs::write(&entry, bad).expect("damage");
                damaged += 1;
                let (packed, files) = pack(&format!("damaged-{damaged}"), true);
                assert_eq!(packed.cache_stats.total_misses(), 1, "{step} entry was trusted");
                assert_same(&files, &expected);
                assert_eq!(fs::read(&entry).expect("repaired"), good);
            }
        }
    }
    assert!(damaged >= 4 * 4, "every step must have cached something: {damaged}");
    assert_eq!(pack("last", true).0.cache_stats.total_misses(), 0);
}

#[test]
fn modules_from_another_encoder_are_never_reused() {
    let fixture = Fixture::new();
    fixture.pack();
    let index = fixture.slot().join("index.json");
    let current = fs::read(&index).expect("index");
    let mut foreign: serde_json::Value = serde_json::from_slice(&current).expect("json");
    let encoder = foreign["encoder"].as_u64().expect("encoder identity");
    foreign["encoder"] = (encoder ^ 1).into();
    fs::write(&index, foreign.to_string()).expect("foreign index");

    let packed = fixture.pack();
    assert_eq!(packed.cache_stats.split_misses, 8);
    assert_eq!(fs::read(&index).expect("index"), current);
    fixture.assert_healed();
}

#[test]
fn temporary_files_of_crashed_builds_are_swept_but_not_those_of_running_ones() {
    let fixture = Fixture::new();
    fixture.pack();
    let slot = fixture.slot();
    let crashed = [
        ".chunk_a.wasm.tmp-999-1",
        ".index.json.tmp-999-2",
        ".shared_0123456789ab.wasm.tmp-999-3",
    ];
    let foreign = [".notes.tmp-999-1", ".chunk_a.wasm.tmp-draft", "chunk_a.wasm.tmp-1-1"];
    for name in crashed.iter().chain(&foreign) {
        fs::write(slot.join(name), b"partial").expect("leftover");
        backdate(&slot.join(name));
    }
    let running = slot.join(".primary.wasm.tmp-999-4");
    fs::write(&running, b"partial").expect("running");

    fixture.assert_healed();
    for name in crashed {
        assert!(!slot.join(name).exists(), "{name} leaked");
    }
    for name in foreign {
        assert!(slot.join(name).exists(), "{name} is not ours");
    }
    assert!(running.exists(), "a concurrent writer still needs its file");
    assert_eq!(files(&slot).len(), 9 + 4);
}
