//! Unit tests for the per-crate `build.rs` spec codegen helper (`nativeview_codegen::build`).

use std::fs;
use std::path::{Path, PathBuf};

use super::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nv_codegen_build_test_{name}_{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("mkdir");
    dir
}

fn minimal_spec(ns: &str, pascal: &str) -> String {
    format!(
        "#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = \"{ns}\")]\n\
         pub mod ffi {{\n\
             /// Ping \"quoted\" \\ line1\n\
             /// line2\n\
             #[nv_hybrid_module(name = \"{pascal}\", binding = \"direct\", impl = \"host\")]\n\
             pub trait {pascal}Spec {{\n\
                 /// Check liveness.\n\
                 fn ping(&self) -> Result<bool, NvModStatus>;\n\
             }}\n\
         }}\n\
         pub use ffi::*;\n"
    )
}

fn write_crate_fixture(dir: &Path, leaves: &[&str], spec_src: &str) {
    fs::create_dir_all(dir.join("src")).expect("src dir");
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\n\
         name = \"nativeview-demo\"\n\
         version = \"0.1.0\"\n\
         edition = \"2024\"\n\n\
         [package.metadata.nativeview]\n\
         spec = \"src/spec.rs\"\n\
         swift_target = \"NativeViewDemoApple\"\n",
    )
    .expect("Cargo.toml");
    fs::write(dir.join("src/spec.rs"), spec_src).expect("spec.rs");
    for leaf in leaves {
        fs::create_dir_all(dir.join(leaf)).expect("leaf dir");
    }
}

#[test]
fn is_spec_generated_filename_is_disjoint_from_abi_tables_and_policies() {
    for spec_file in [
        "ClipboardHybridAbi.generated.h",
        "ClipboardHybridSpec.generated.hpp",
        "ClipboardHybridWire.generated.h",
        "ClipboardHybridSpec.generated.swift",
        "ClipboardHybridSpec.generated.kt",
        "ClipboardHybridJni.generated.cpp",
        "clipboard_hybrid.generated.ts",
        "clipboard_hybrid.generated.dart",
        "clipboard_hybrid_types.generated.dart",
    ] {
        assert!(
            is_spec_generated_filename(spec_file),
            "expected spec filename: {spec_file}"
        );
    }
    for non_spec_file in [
        "nv_camera_tables.generated.h",
        "nv_camera_tables.generated.swift",
        "nv_camera_tables.generated.dart",
        "nv_clipboard_policy.generated.h",
        "nv_clipboard_policy.generated.ts",
        "nv_linking_contract.generated.h",
        "nv_abi.generated.h",
        "Host.swift",
        "clipboard.ts",
    ] {
        assert!(
            !is_spec_generated_filename(non_spec_file),
            "non-spec file must NOT match: {non_spec_file}"
        );
    }
}

#[test]
fn emits_all_present_leaves_preserves_mtime_and_prunes_only_stale_spec_files() {
    let root = temp_dir("full");
    let crate_dir = root.join("demo");
    let out_dir = root.join("out");
    let api_dir = root.join("target_api");
    write_crate_fixture(
        &crate_dir,
        &["cxx", "apple", "android", "web", "dart"],
        &minimal_spec("demo", "Demo"),
    );

    // Plant a sibling table file (owned by abi-codegen, must NOT be deleted) and a stale hybrid
    // file (owned by this crate, MUST be deleted).
    let cxx_dir = crate_dir.join("cxx/include/nv/demo");
    fs::create_dir_all(&cxx_dir).unwrap();
    let table_file = cxx_dir.join("nv_demo_tables.generated.h");
    let stale_spec_file = cxx_dir.join("OldDemoHybridAbi.generated.h");
    fs::write(&table_file, "// table\n").unwrap();
    fs::write(&stale_spec_file, "// stale\n").unwrap();

    let opts = EmitSpecOptions {
        crate_dir: &crate_dir,
        out_dir: Some(&out_dir),
        target_docs_api_dir: Some(&api_dir),
        source_file_prefix: Some("packages/modules/demo"),
        check: false,
        emit_cargo_directives: false,
    };

    // First run writes every leaf file, removes stale spec file, keeps sibling table file.
    let first = emit_spec_bindings_with(&opts).expect("first emit");
    assert!(!first.written_files.is_empty());
    assert!(first.unchanged_files.is_empty());
    assert_eq!(first.removed_stale_files, vec![stale_spec_file.clone()]);
    assert!(first.skipped_leaves.is_empty());
    assert!(!stale_spec_file.exists(), "stale spec file must be deleted");
    assert!(table_file.is_file(), "sibling table file must be preserved");
    assert!(out_dir.join(SPEC_API_OUT_FILE).is_file());
    assert!(api_dir.join("nativeview-demo.json").is_file());

    // Record mtime of one generated header and verify second run does not rewrite it.
    let abi_h = crate_dir.join("cxx/include/nv/demo/DemoHybridAbi.generated.h");
    assert!(abi_h.is_file());
    let mtime_before = fs::metadata(&abi_h).unwrap().modified().unwrap();

    let second = emit_spec_bindings_with(&opts).expect("second emit");
    assert!(second.written_files.is_empty(), "second run must not rewrite unchanged files");
    assert_eq!(second.unchanged_files.len(), first.written_files.len());
    assert!(second.removed_stale_files.is_empty());
    let mtime_after = fs::metadata(&abi_h).unwrap().modified().unwrap();
    assert_eq!(mtime_before, mtime_after, "mtime must be preserved on unchanged files");

    // Check mode passes cleanly when up to date.
    let check_ok = check_spec_bindings_in(&crate_dir).expect("check mode ok");
    assert_eq!(check_ok.unchanged_files.len(), first.written_files.len());

    // Check mode catches both drifted content and stale spec files without deleting them.
    fs::write(&abi_h, "// drifted\n").unwrap();
    fs::write(&stale_spec_file, "// stale again\n").unwrap();
    let err = check_spec_bindings_in(&crate_dir)
        .expect_err("check mode must catch drift + stale")
        .to_string();
    assert!(err.contains("DemoHybridAbi.generated.h (content drifted)"), "{err}");
    assert!(err.contains("OldDemoHybridAbi.generated.h (stale"), "{err}");
    assert!(stale_spec_file.is_file(), "check mode must never delete stale files");

    // Verify GeneratedApi JSON structure contains escaped quotes, all 5 languages, and source_file.
    let api_raw = fs::read_to_string(api_dir.join("nativeview-demo.json")).unwrap();
    assert!(api_raw.contains("\"crate_name\":\"nativeview-demo\""), "{api_raw}");
    assert!(
        api_raw.contains("\"source_file\":\"packages/modules/demo/src/spec.rs\""),
        "{api_raw}"
    );
    for lang in ["cpp", "swift", "kotlin", "typescript", "dart"] {
        assert!(api_raw.contains(&format!("\"language\":\"{lang}\"")), "missing {lang}: {api_raw}");
    }
    assert!(api_raw.contains("\\\"quoted\\\""), "must escape quotes in JSON: {api_raw}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn skips_absent_leaves_for_published_registry_crates() {
    let root = temp_dir("published");
    let crate_dir = root.join("published_crate");
    let out_dir = root.join("out");
    // Published crate tarball ships only Cargo.toml + src/spec.rs (no foreign leaf directories).
    write_crate_fixture(&crate_dir, &[], &minimal_spec("demo", "Demo"));

    let report = emit_spec_bindings_with(&EmitSpecOptions {
        crate_dir: &crate_dir,
        out_dir: Some(&out_dir),
        target_docs_api_dir: None,
        source_file_prefix: None,
        check: false,
        emit_cargo_directives: false,
    })
    .expect("published crate with absent leaves must succeed");

    assert!(report.written_files.is_empty());
    assert_eq!(report.skipped_leaves, vec!["android", "apple", "cxx", "dart", "web"]);
    assert!(out_dir.join(SPEC_API_OUT_FILE).is_file());
    for leaf in ["cxx", "apple", "android", "web", "dart"] {
        assert!(
            !crate_dir.join(leaf).exists(),
            "must not create absent leaf directory `{leaf}`"
        );
    }

    let _ = fs::remove_dir_all(&root);
}

#[cfg(unix)]
#[test]
fn skips_readonly_leaf_directories_gracefully() {
    use std::os::unix::fs::PermissionsExt;

    let root = temp_dir("readonly");
    let crate_dir = root.join("ro_crate");
    let out_dir = root.join("out");
    write_crate_fixture(&crate_dir, &["cxx"], &minimal_spec("demo", "Demo"));

    let cxx_dir = crate_dir.join("cxx");
    fs::set_permissions(&cxx_dir, fs::Permissions::from_mode(0o555)).unwrap();

    let res = emit_spec_bindings_with(&EmitSpecOptions {
        crate_dir: &crate_dir,
        out_dir: Some(&out_dir),
        target_docs_api_dir: None,
        source_file_prefix: None,
        check: false,
        emit_cargo_directives: false,
    });

    // Restore permissions before asserting so temp cleanup always succeeds.
    let _ = fs::set_permissions(&cxx_dir, fs::Permissions::from_mode(0o755));

    let report = res.expect("read-only leaf dir must be skipped cleanly");
    assert!(report.written_files.is_empty());
    assert!(report.skipped_leaves.contains(&"cxx"));
    assert!(out_dir.join(SPEC_API_OUT_FILE).is_file());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn tracks_included_spec_files_and_derives_target_dir_from_cachedir_tag() {
    let root = temp_dir("includes");
    let crate_dir = root.join("inc_crate");
    fs::create_dir_all(crate_dir.join("src/schema")).unwrap();
    fs::write(
        crate_dir.join("Cargo.toml"),
        "[package]\nname = \"nativeview-inc\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\
         [package.metadata.nativeview]\nspec = \"src/spec.rs\"\n",
    )
    .unwrap();
    fs::write(
        crate_dir.join("src/spec.rs"),
        "#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = \"inc\")]\n\
         pub mod ffi {\n\
             include!(\"schema/service.rs\");\n\
         }\n",
    )
    .unwrap();
    fs::write(
        crate_dir.join("src/schema/service.rs"),
        "#[nv_hybrid_module(name = \"Inc\", binding = \"direct\", impl = \"host\")]\n\
         pub trait IncSpec {\n\
             fn ping(&self) -> Result<bool, NvModStatus>;\n\
         }\n",
    )
    .unwrap();

    let report = emit_spec_bindings_with(&EmitSpecOptions {
        crate_dir: &crate_dir,
        out_dir: None,
        target_docs_api_dir: None,
        source_file_prefix: None,
        check: false,
        emit_cargo_directives: false,
    })
    .expect("spec with include! must succeed");
    assert_eq!(
        report.included_files,
        vec![crate_dir.join("src/schema/service.rs")]
    );

    // Target dir detection with cross-target triple + CACHEDIR.TAG.
    let fake_target = root.join("my_target");
    let cross_out = fake_target.join("wasm32-unknown-unknown/debug/build/demo-1234/out");
    fs::create_dir_all(&cross_out).unwrap();
    fs::write(fake_target.join("CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55\n")
        .unwrap();
    assert_eq!(target_dir_from_out_dir(&cross_out), Some(fake_target));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn stamp_sha256_and_drift_detection_fail_loudly_on_stale_bindings_or_spec_edits() {
    // NIST FIPS 180-4 test vectors.
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let root = temp_dir("stamp");
    let crate_dir = root.join("demo");
    write_crate_fixture(&crate_dir, &["android", "web"], &minimal_spec("demo", "Demo"));

    let opts = EmitSpecOptions {
        crate_dir: &crate_dir,
        out_dir: None,
        target_docs_api_dir: None,
        source_file_prefix: None,
        check: false,
        emit_cargo_directives: false,
    };
    emit_spec_bindings_with(&opts).expect("emit with stamp");
    let stamp_path = crate_dir.join(SPEC_STAMP_FILE);
    assert!(stamp_path.is_file(), "nv_spec.generated.stamp must be emitted");
    verify_spec_stamp_in(&crate_dir).expect("fresh stamp must verify");
    check_spec_bindings_in(&crate_dir).expect("check mode must pass when stamp + leaves match");

    // Mutate a generated Kotlin file -> both verify_spec_stamp_in and check_spec_bindings_in fail.
    let kt_path = crate_dir.join("android/src/main/kotlin/io/github/nativeview/hybrid/DemoHybridSpec.generated.kt");
    let orig_kt = fs::read(&kt_path).expect("read kt");
    fs::write(&kt_path, "// stale SERVICE_ID = 0x0018\n").unwrap();
    let err = verify_spec_stamp_in(&crate_dir).expect_err("stale kt must fail stamp verification");
    assert!(err.contains("DemoHybridSpec.generated.kt"), "unexpected error: {err}");
    fs::write(&kt_path, orig_kt).unwrap();
    verify_spec_stamp_in(&crate_dir).expect("restored kt verifies again");

    // Mutate src/spec.rs -> stamp verification fails loudly.
    fs::write(crate_dir.join("src/spec.rs"), &minimal_spec("demo", "DemoRenamed")).unwrap();
    let err = verify_spec_stamp_in(&crate_dir).expect_err("edited spec must fail stamp verification");
    assert!(err.contains("src/spec.rs"), "unexpected error: {err}");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn emit_spec_bindings_skips_manifest_writes_in_packaged_tarball() {
    let root = temp_dir("packaged-tarball");
    let crate_dir = root.join("demo");
    let out_dir = root.join("out");
    write_crate_fixture(&crate_dir, &["apple", "cxx", "dart"], &minimal_spec("demo", "Demo"));
    fs::write(crate_dir.join("Cargo.toml.orig"), "[package]\nname = \"demo\"\n").unwrap();

    let opts = EmitSpecOptions {
        crate_dir: &crate_dir,
        out_dir: Some(&out_dir),
        target_docs_api_dir: None,
        source_file_prefix: None,
        check: false,
        emit_cargo_directives: false,
    };
    let report = emit_spec_bindings_with(&opts).expect("packaged emit must succeed");
    assert!(report.written_files.is_empty(), "must not write into packaged crate_dir");
    assert!(
        !crate_dir.join(SPEC_STAMP_FILE).exists(),
        "must not create nv_spec.generated.stamp in packaged crate_dir"
    );
    assert!(
        !crate_dir.join("dart/lib/src/demo_hybrid.generated.dart").exists(),
        "must not write generated leaf files in packaged crate_dir"
    );
    assert!(
        out_dir.join(SPEC_API_OUT_FILE).is_file(),
        "OUT_DIR nv_spec_api.json is still emitted"
    );

    let _ = fs::remove_dir_all(&root);
}
