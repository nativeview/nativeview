use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;

use super::*;

fn write_bundle(stage: &Path, version: &str) {
    fs::create_dir_all(stage.join("dist")).unwrap();
    fs::create_dir_all(stage.join("assets/icons")).unwrap();
    fs::write(stage.join("dist/app.js"), format!("export const v = {version:?};\n")).unwrap();
    fs::write(stage.join("dist/app.wasm"), format!("\0asm\x01\0\0\0{version}")).unwrap();
    fs::write(stage.join("dist/chunk_lazy.js"), format!("export const c = {version:?};\n")).unwrap();
    fs::write(stage.join("dist/chunk_lazy.wasm"), format!("\0asm-chunk-{version}")).unwrap();
    fs::write(stage.join("assets/icons/house.svg"), format!("<svg>{version}</svg>")).unwrap();
}

fn publish_version(out_dir: &Path, version: &str) -> (String, PathBuf) {
    let stage = StageDirGuard::create_in(out_dir, "stage").unwrap();
    write_bundle(stage.path(), version);
    let staged = StagedWebBundle::from_guard(stage).unwrap();
    let hash = staged.hash().to_owned();
    let dest = publish_staged_bundle(
        staged,
        out_dir,
        ShellBundleEntries {
            js_rel: "dist/app.js",
            wasm_rel: "dist/app.wasm",
            assets_rel: Some("assets"),
        },
    )
    .unwrap();
    (hash, dest)
}

#[test]
fn published_manifest_never_precedes_assets_and_preserves_existing_entries() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out_dir = tmp.path().join("pkg/app");

    // Pre-existing files and directories in out_dir must never be erased on publish.
    fs::create_dir_all(out_dir.join("dist")).unwrap();
    fs::write(out_dir.join("dist/keep.js"), "keep").unwrap();
    fs::write(out_dir.join("assets.manifest.json"), "{}").unwrap();

    let (h1, d1) = publish_version(&out_dir, "v1");
    assert_eq!(d1, out_dir.join(BUNDLES_DIR).join(&h1));
    assert!(d1.join("assets/icons/house.svg").is_file());
    assert_eq!(fs::read_to_string(out_dir.join("dist/keep.js")).unwrap(), "keep");
    assert_eq!(fs::read_to_string(out_dir.join("assets.manifest.json")).unwrap(), "{}");

    let m1 = fs::read_to_string(out_dir.join("manifest.json")).unwrap();
    assert!(m1.contains(&format!("\"js\":\"{BUNDLES_DIR}/{h1}/dist/app.js\"")), "{m1}");
    assert!(m1.contains(&format!("\"wasm\":\"{BUNDLES_DIR}/{h1}/dist/app.wasm\"")), "{m1}");
    assert!(m1.contains(&format!("\"hash\":\"{h1}\"")), "{m1}");
    assert!(m1.contains(&format!("\"assets\":\"{BUNDLES_DIR}/{h1}/assets\"")), "{m1}");

    let (h2, d2) = publish_version(&out_dir, "v2");
    assert_ne!(h1, h2);
    assert_eq!(d2, out_dir.join(BUNDLES_DIR).join(&h2));
    assert_eq!(fs::read_to_string(d2.join("assets/icons/house.svg")).unwrap(), "<svg>v2</svg>");
    assert!(
        out_dir.join(BUNDLES_DIR).join(&h1).join("assets/icons/house.svg").is_file(),
        "prior generation stays intact after manifest swap"
    );
}

#[test]
fn concurrent_publishers_and_reader_always_observe_complete_consistent_bundles() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out_dir = Arc::new(tmp.path().join("pkg/app"));

    // Seed initial bundle so manifest.json is live before the reader starts.
    publish_version(&out_dir, "seed");

    let done = Arc::new(AtomicBool::new(false));
    let reader_out = Arc::clone(&out_dir);
    let reader_done = Arc::clone(&done);
    let reader = thread::spawn(move || {
        let mut reads = 0usize;
        while !reader_done.load(Ordering::Relaxed) || reads < 50 {
            // Read manifest.json, then immediately open JS, WASM, lazy chunk, and SVG asset
            // from THAT manifest while writers publish newer generations concurrently.
            let raw = fs::read_to_string(reader_out.join("manifest.json"))
                .expect("manifest.json must never vanish during concurrent publishes");
            assert!(raw.starts_with('{') && raw.ends_with("}\n"), "partial manifest: {raw:?}");
            let js_rel = extract_json_string_field(&raw, "\"js\"").expect("js");
            let wasm_rel = extract_json_string_field(&raw, "\"wasm\"").expect("wasm");
            let assets_rel = extract_json_string_field(&raw, "\"assets\"").expect("assets");
            let js = fs::read_to_string(reader_out.join(&js_rel)).expect("js must stay readable");
            let wasm = fs::read(reader_out.join(&wasm_rel)).expect("wasm must stay readable");
            let chunk = fs::read(reader_out.join(&wasm_rel).parent().unwrap().join("chunk_lazy.wasm"))
                .expect("lazy chunk must stay readable");
            let svg = fs::read_to_string(reader_out.join(&assets_rel).join("icons/house.svg"))
                .expect("asset must stay readable");
            let tag = js.split('"').nth(1).expect("tag");
            assert_eq!(wasm, format!("\0asm\x01\0\0\0{tag}").as_bytes());
            assert_eq!(chunk, format!("\0asm-chunk-{tag}").as_bytes());
            assert_eq!(svg, format!("<svg>{tag}</svg>"));
            reads += 1;
        }
        reads
    });

    let mut writers = Vec::new();
    for worker in 0..3 {
        let out = Arc::clone(&out_dir);
        writers.push(thread::spawn(move || {
            for iter in 0..10 {
                let tag = format!("w{worker}-i{iter}");
                let stage = StageDirGuard::create_in(&out, &format!("w{worker}")).unwrap();
                write_bundle(stage.path(), &tag);
                let staged = StagedWebBundle::from_guard(stage).unwrap();
                publish_staged_bundle(
                    staged,
                    &out,
                    ShellBundleEntries {
                        js_rel: "dist/app.js",
                        wasm_rel: "dist/app.wasm",
                        assets_rel: Some("assets"),
                    },
                )
                .expect("concurrent publish must succeed");
            }
        }));
    }
    for w in writers {
        w.join().expect("writer thread panicked");
    }
    done.store(true, Ordering::Relaxed);
    let reads = reader.join().expect("reader thread panicked");
    assert!(reads >= 50);

    // No orphaned staging dirs or temp manifest files remain.
    let leftovers: Vec<String> = fs::read_dir(&*out_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(".w") || n.starts_with(".manifest.json.tmp"))
        .collect();
    assert!(leftovers.is_empty(), "orphaned temp entries remain: {leftovers:?}");
}

#[test]
fn copy_regular_tree_skips_symlinks_and_preserves_nested_files() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    let dst = tmp.path().join("dst");
    let outside = tmp.path().join("secret.txt");
    fs::create_dir_all(src.join("icons")).unwrap();
    fs::write(src.join("icons/house.svg"), "<svg/>").unwrap();
    fs::write(&outside, "secret").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, src.join("icons/escape.txt")).unwrap();

    let count = copy_regular_tree(&src, &dst).unwrap();
    assert_eq!(count, 1);
    assert_eq!(fs::read_to_string(dst.join("icons/house.svg")).unwrap(), "<svg/>");
    assert!(!dst.join("icons/escape.txt").exists(), "symlinks must not be copied");
}

#[test]
fn publish_never_deletes_foreign_files_dirs_or_colliding_stage_paths() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out_dir = tmp.path().join("site");
    fs::create_dir_all(out_dir.join("photos")).unwrap();
    fs::create_dir_all(out_dir.join("dist")).unwrap();
    fs::create_dir_all(out_dir.join("deadbeef01234567")).unwrap();
    fs::write(out_dir.join("index.html"), "<html>user site</html>").unwrap();
    fs::write(out_dir.join("photos/holiday.jpg"), b"JPEG-BYTES").unwrap();
    fs::write(out_dir.join("dist/legacy.js"), "legacy").unwrap();
    fs::write(out_dir.join("assets.manifest.json"), "{\"user\":true}").unwrap();
    fs::write(out_dir.join("deadbeef01234567/keep.txt"), "foreign hex dir").unwrap();

    // Pre-occupy the next staging directory names (both a directory and a regular file)
    // so `StageDirGuard::create_in` collides and must skip them without removing anything.
    let pid = std::process::id();
    let next_seq = STAGE_SEQ.load(Ordering::Relaxed);
    let colliding_dir = out_dir.join(format!(".stage-{pid}-{next_seq}"));
    let colliding_file = out_dir.join(format!(".stage-{pid}-{}", next_seq + 1));
    fs::create_dir_all(&colliding_dir).unwrap();
    fs::write(colliding_dir.join("keep.txt"), "must survive collision").unwrap();
    fs::write(&colliding_file, "must survive file collision").unwrap();

    let s1 = StageDirGuard::create_in(&out_dir, "stage").unwrap();
    assert_ne!(s1.path(), colliding_dir);
    assert_ne!(s1.path(), colliding_file);
    write_bundle(s1.path(), "v1");
    let b1 = StagedWebBundle::from_guard(s1).unwrap();
    let h1 = b1.hash().to_owned();
    publish_staged_bundle(
        b1,
        &out_dir,
        ShellBundleEntries {
            js_rel: "dist/app.js",
            wasm_rel: "dist/app.wasm",
            assets_rel: Some("assets"),
        },
    )
    .unwrap();

    let (h2, _) = publish_version(&out_dir, "v2");
    assert_ne!(h1, h2);

    assert_eq!(fs::read_to_string(out_dir.join("index.html")).unwrap(), "<html>user site</html>");
    assert_eq!(fs::read(out_dir.join("photos/holiday.jpg")).unwrap(), b"JPEG-BYTES");
    assert_eq!(fs::read_to_string(out_dir.join("dist/legacy.js")).unwrap(), "legacy");
    assert_eq!(fs::read_to_string(out_dir.join("assets.manifest.json")).unwrap(), "{\"user\":true}");
    assert_eq!(
        fs::read_to_string(out_dir.join("deadbeef01234567/keep.txt")).unwrap(),
        "foreign hex dir"
    );
    assert_eq!(
        fs::read_to_string(colliding_dir.join("keep.txt")).unwrap(),
        "must survive collision"
    );
    assert_eq!(
        fs::read_to_string(&colliding_file).unwrap(),
        "must survive file collision"
    );
    assert!(out_dir.join(BUNDLES_DIR).join(&h1).join("dist/app.wasm").is_file());
    assert!(out_dir.join(BUNDLES_DIR).join(&h2).join("dist/app.wasm").is_file());
}

#[test]
fn paused_reader_loads_old_wasm_lazy_chunk_and_assets_from_owned_bundles_dir() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out_dir = tmp.path().join("pkg/app");

    // Seed foreign entries in out_dir AND an unmarked foreign hex dir inside nv-bundles/.
    fs::create_dir_all(out_dir.join("photos")).unwrap();
    fs::write(out_dir.join("index.html"), "<html>keep</html>").unwrap();
    fs::write(out_dir.join("photos/keep.jpg"), b"IMG").unwrap();

    let (ha, dest_a) = publish_version(&out_dir, "A");
    assert_eq!(dest_a, out_dir.join(BUNDLES_DIR).join(&ha));
    let manifest_a = fs::read_to_string(out_dir.join("manifest.json")).unwrap();
    let js_a = extract_json_string_field(&manifest_a, "\"js\"").unwrap();
    let wasm_a = extract_json_string_field(&manifest_a, "\"wasm\"").unwrap();
    let assets_a = extract_json_string_field(&manifest_a, "\"assets\"").unwrap();
    assert!(
        js_a.starts_with(&format!("{BUNDLES_DIR}/{ha}/")),
        "manifest must point into {BUNDLES_DIR}/: {manifest_a}"
    );

    // Plant an unmarked foreign 16-hex directory inside nv-bundles/ as well.
    let foreign_in_bundles = out_dir.join(BUNDLES_DIR).join("cafebabe01234567");
    fs::create_dir_all(&foreign_in_bundles).unwrap();
    fs::write(foreign_in_bundles.join("keep.txt"), "foreign-inside-bundles").unwrap();

    // Reader pauses after reading A's manifest while B and C are published.
    let (hb, dest_b) = publish_version(&out_dir, "B");
    let (hc, dest_c) = publish_version(&out_dir, "C");
    assert_ne!(ha, hb);
    assert_ne!(hb, hc);

    // Paused reader now fetches A's JS, WASM, lazy split chunk, and asset.
    assert_eq!(fs::read_to_string(out_dir.join(&js_a)).unwrap(), "export const v = \"A\";\n");
    assert_eq!(fs::read(out_dir.join(&wasm_a)).unwrap(), b"\0asm\x01\0\0\0A");
    assert_eq!(
        fs::read_to_string(out_dir.join(&js_a).parent().unwrap().join("chunk_lazy.js")).unwrap(),
        "export const c = \"A\";\n"
    );
    assert_eq!(
        fs::read(out_dir.join(&wasm_a).parent().unwrap().join("chunk_lazy.wasm")).unwrap(),
        b"\0asm-chunk-A"
    );
    assert_eq!(
        fs::read_to_string(out_dir.join(&assets_a).join("icons/house.svg")).unwrap(),
        "<svg>A</svg>"
    );

    // Age A (2h) and B (1h), leave C fresh (0s).
    let now = SystemTime::now();
    fs::File::open(dest_a.join(GEN_MARKER))
        .unwrap()
        .set_modified(now - Duration::from_secs(7200))
        .unwrap();
    fs::File::open(dest_b.join(GEN_MARKER))
        .unwrap()
        .set_modified(now - Duration::from_secs(3600))
        .unwrap();

    // Separate collector with min_age = 3h keeps everything (including A).
    let none_yet = collect_old_bundles_at(
        &out_dir,
        CollectPolicy {
            keep_previous: 0,
            min_age: Duration::from_secs(10_800),
        },
        now,
    )
    .unwrap();
    assert_eq!(none_yet, CollectReport { removed_dirs: 0, freed_bytes: 0 });
    assert!(dest_a.is_dir());

    // Collect with keep_previous = 1, min_age = 30m: removes ONLY A, preserves live C, previous B,
    // all foreign entries in out_dir, and the unmarked hex dir inside nv-bundles/.
    let report = collect_old_bundles_at(
        &out_dir,
        CollectPolicy {
            keep_previous: 1,
            min_age: Duration::from_secs(1800),
        },
        now,
    )
    .unwrap();
    assert_eq!(report.removed_dirs, 1);
    assert!(report.freed_bytes > 0);
    assert!(!dest_a.exists(), "expired generation A collected");
    assert!(dest_b.join("dist/app.wasm").is_file(), "retained previous generation B stays");
    assert!(dest_c.join("dist/app.wasm").is_file(), "live generation C stays");
    assert_eq!(fs::read_to_string(out_dir.join("index.html")).unwrap(), "<html>keep</html>");
    assert_eq!(fs::read(out_dir.join("photos/keep.jpg")).unwrap(), b"IMG");
    assert_eq!(
        fs::read_to_string(foreign_in_bundles.join("keep.txt")).unwrap(),
        "foreign-inside-bundles"
    );

    // Without a valid owner marker or manifest.json, collector deletes nothing.
    fs::remove_file(out_dir.join(BUNDLES_DIR).join(OWNER_MARKER)).unwrap();
    let unowned = collect_old_bundles_at(
        &out_dir,
        CollectPolicy {
            keep_previous: 0,
            min_age: Duration::ZERO,
        },
        now,
    )
    .unwrap();
    assert_eq!(unowned, CollectReport { removed_dirs: 0, freed_bytes: 0 });
    assert!(dest_b.is_dir(), "must never collect without verified owner marker");
}

#[test]
fn preexisting_non_empty_nv_bundles_dir_is_never_claimed_by_collector() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out_dir = tmp.path().join("site");
    let pre = out_dir.join(BUNDLES_DIR).join("user-folder");
    fs::create_dir_all(&pre).unwrap();
    fs::write(pre.join("keep.txt"), "user-data").unwrap();

    let (_h1, d1) = publish_version(&out_dir, "v1");
    let (_h2, _d2) = publish_version(&out_dir, "v2");

    assert!(
        !out_dir.join(BUNDLES_DIR).join(OWNER_MARKER).exists(),
        "pre-existing non-empty nv-bundles/ must not receive an owner marker"
    );
    let report = collect_old_bundles(
        &out_dir,
        CollectPolicy {
            keep_previous: 0,
            min_age: Duration::ZERO,
        },
    )
    .unwrap();
    assert_eq!(report, CollectReport { removed_dirs: 0, freed_bytes: 0 });
    assert_eq!(fs::read_to_string(pre.join("keep.txt")).unwrap(), "user-data");
    assert!(d1.is_dir());
}
