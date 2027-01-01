//! Post-processing pipeline unit tests for `--target wasm-guest` (SHA-256, metadata,
//! graceful fallback when optional tools are absent, debug skips, and real `wasm-opt`/`brotli`).

use std::fs;
use std::process::Command;

use nativeview_abi::{MAX_GUEST_WASM_BYTES, NV_GUEST_ABI_VERSION};
use nativeview_cli::manifest::NvManifest;
use tempfile::tempdir;

use super::tests::{minimal_valid_wasm_with_custom_name_section, sample_app};
use super::{
    post_process_wasm_guest, wasm_guest_opt_passes, ExternalTool, WasmGuestMetadata,
    WasmGuestPostProcessOptions, WASM_GUEST_META_FILENAME, WASM_GUEST_META_SCHEMA_VERSION,
    WASM_OPT_PASSES,
};
use crate::build::pipeline::{format_built_app_summary, BuiltAppArtifact};
use crate::cargo_env::sdk::sha256_file_hex;

#[test]
fn post_process_emits_sha256_and_metadata_with_graceful_tool_absence_fallback() {
    let dir = tempdir().expect("tempdir");
    let raw_wasm = minimal_valid_wasm_with_custom_name_section();
    let src_wasm = dir.path().join("compiled.wasm");
    fs::write(&src_wasm, &raw_wasm).expect("write compiled wasm");
    let expected_sha = sha256_file_hex(&src_wasm).expect("sha256");

    let out_dir = dir.path().join("out");
    let app = sample_app(false);
    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Demo Guest"
id = "org.nativeview.demo.guest"
"#,
    )
    .expect("manifest");

    // Pre-seed a stale `.wasm.br` to ensure fallback without brotli clears stale sidecars.
    fs::create_dir_all(&out_dir).expect("create out_dir");
    let stale_br = out_dir.join("demo_guest.wasm.br");
    fs::write(&stale_br, b"stale-brotli").expect("write stale br");

    let opts = WasmGuestPostProcessOptions {
        release: true,
        wasm_opt: ExternalTool::default_path("WASM_OPT", "nv-nonexistent-wasm-opt-binary-xyz"),
        brotli: ExternalTool::default_path("BROTLI", "nv-nonexistent-brotli-binary-xyz"),
    };
    let built = post_process_wasm_guest(&src_wasm, &app, &manifest, &out_dir, &opts)
        .expect("must gracefully fall back when wasm-opt and brotli are absent");

    assert_eq!(built.wasm_path, out_dir.join("demo_guest.wasm"));
    assert_eq!(built.brotli_path, None);
    assert!(!stale_br.exists(), "stale .wasm.br must be removed when brotli is skipped");
    assert_eq!(built.meta_path, out_dir.join(WASM_GUEST_META_FILENAME));
    assert!(!built.metadata.optimized);
    assert_eq!(built.metadata.sha256, expected_sha);
    assert_eq!(built.metadata.size_bytes, raw_wasm.len() as u64);
    assert_eq!(built.metadata.guest_abi_version, NV_GUEST_ABI_VERSION);
    assert_eq!(built.metadata.schema_version, WASM_GUEST_META_SCHEMA_VERSION);
    assert_eq!(built.metadata.wasm, "demo_guest.wasm");
    assert_eq!(built.metadata.wasm_br, None);
    assert_eq!(built.metadata.brotli_size_bytes, None);
    assert_eq!(built.metadata.app_id, "org.nativeview.demo.guest");
    assert_eq!(built.metadata.name, "Demo Guest");
    assert_eq!(built.metadata.profile, "release");
    assert_eq!(built.metadata.required_modules, vec!["camera", "haptics"]);
    assert_eq!(
        built.metadata.table_schema_hash,
        format!("0x{:016x}", nativeview_tables::tables::core_tables_schema_hash())
    );
    assert!(
        built.notes.iter().any(|n| n.contains("wasm-opt") && n.contains("not found")),
        "expected wasm-opt fallback note, got: {:?}",
        built.notes
    );
    assert!(
        built.notes.iter().any(|n| n.contains("brotli") && n.contains("not found")),
        "expected brotli fallback note, got: {:?}",
        built.notes
    );

    // Written metadata JSON round-trips cleanly and omits absent brotli fields.
    let raw_json = fs::read_to_string(&built.meta_path).expect("read metadata json");
    assert!(!raw_json.contains("wasm_br"), "json should omit null wasm_br: {raw_json}");
    let parsed: WasmGuestMetadata = serde_json::from_str(&raw_json).expect("parse metadata json");
    assert_eq!(parsed, built.metadata);

    // Summary formatting covers wasm path, size, sha256, and metadata path.
    let summary = format_built_app_summary(&BuiltAppArtifact::WasmGuest {
        wasm_path: built.wasm_path.clone(),
        brotli_path: None,
        meta_path: built.meta_path.clone(),
        sha256: built.metadata.sha256.clone(),
        size_bytes: built.metadata.size_bytes,
        brotli_size_bytes: None,
        optimized: false,
    });
    assert!(summary.contains("demo_guest.wasm"));
    assert!(summary.contains(&expected_sha));
    assert!(summary.contains(WASM_GUEST_META_FILENAME));
}

#[test]
fn post_process_debug_skips_optimizers_and_errors_on_missing_source() {
    let dir = tempdir().expect("tempdir");
    let app = sample_app(false);
    let manifest = NvManifest::default();
    let out_dir = dir.path().join("out");

    let missing_err = post_process_wasm_guest(
        &dir.path().join("missing.wasm"),
        &app,
        &manifest,
        &out_dir,
        &WasmGuestPostProcessOptions::from_env(false),
    )
    .expect_err("missing source wasm must fail");
    assert!(missing_err.contains("not found"), "got: {missing_err}");

    let src_wasm = dir.path().join("debug.wasm");
    let raw = minimal_valid_wasm_with_custom_name_section();
    fs::write(&src_wasm, &raw).expect("write debug wasm");
    fs::create_dir_all(&out_dir).expect("create out_dir");
    let stale_br = out_dir.join("demo_guest.wasm.br");
    fs::write(&stale_br, b"old-release-br").expect("stale br");

    let built = post_process_wasm_guest(
        &src_wasm,
        &app,
        &manifest,
        &out_dir,
        &WasmGuestPostProcessOptions {
            release: false,
            wasm_opt: ExternalTool::default_path("WASM_OPT", "wasm-opt"),
            brotli: ExternalTool::default_path("BROTLI", "brotli"),
        },
    )
    .expect("debug post-process");
    assert!(!built.metadata.optimized);
    assert_eq!(built.metadata.profile, "debug");
    assert_eq!(built.metadata.size_bytes, raw.len() as u64);
    assert!(built.brotli_path.is_none());
    assert!(!stale_br.exists(), "debug build must prune stale .wasm.br");
    assert!(built.notes.is_empty());
}

#[test]
fn post_process_runs_real_wasm_opt_and_brotli_when_available_and_rejects_corrupt_wasm() {
    let has_wasm_opt =
        Command::new("wasm-opt").arg("--version").output().is_ok_and(|o| o.status.success());
    let has_brotli =
        Command::new("brotli").arg("--version").output().is_ok_and(|o| o.status.success());
    if !has_wasm_opt && !has_brotli {
        return;
    }

    let dir = tempdir().expect("tempdir");
    let raw = minimal_valid_wasm_with_custom_name_section();
    let src_wasm = dir.path().join("input.wasm");
    fs::write(&src_wasm, &raw).expect("write wasm");
    let raw_sha = sha256_file_hex(&src_wasm).expect("raw sha");

    let app = sample_app(false);
    let manifest = NvManifest::default();
    let out_dir = dir.path().join("release-out");
    let opts = WasmGuestPostProcessOptions {
        release: true,
        wasm_opt: ExternalTool::default_path(
            "WASM_OPT",
            if has_wasm_opt { "wasm-opt" } else { "nv-absent-wasm-opt" },
        ),
        brotli: ExternalTool::default_path(
            "BROTLI",
            if has_brotli { "brotli" } else { "nv-absent-brotli" },
        ),
    };

    let built = post_process_wasm_guest(&src_wasm, &app, &manifest, &out_dir, &opts)
        .expect("release post-process with installed tools");

    let actual_wasm_sha = sha256_file_hex(&built.wasm_path).expect("final wasm sha");
    assert_eq!(built.metadata.sha256, actual_wasm_sha);
    assert_eq!(
        built.metadata.size_bytes,
        fs::metadata(&built.wasm_path).expect("stat wasm").len()
    );

    if has_wasm_opt {
        assert!(built.metadata.optimized);
        assert!(
            built.metadata.size_bytes < raw.len() as u64,
            "wasm-opt --strip-debug should strip the custom name section ({} < {})",
            built.metadata.size_bytes,
            raw.len()
        );
        assert_ne!(built.metadata.sha256, raw_sha, "sha256 must reflect post-opt bytes");
        assert!(wasm_guest_opt_passes().any(|pass| pass == "--strip-debug"));

        // Corrupt wasm must fail loudly when wasm-opt IS present (never silently ship bad bytes).
        let bad_wasm = dir.path().join("corrupt.wasm");
        fs::write(&bad_wasm, b"not-a-valid-wasm-binary").expect("write bad wasm");
        let err =
            post_process_wasm_guest(&bad_wasm, &app, &manifest, &dir.path().join("bad-out"), &opts)
                .expect_err("corrupt wasm must fail wasm-opt");
        assert!(err.contains("wasm-opt"), "got: {err}");
    }

    if has_brotli {
        let br_path = built.brotli_path.as_ref().expect("expected .wasm.br sidecar");
        assert!(br_path.is_file());
        let br_len = fs::metadata(br_path).expect("stat br").len();
        assert!(br_len > 0);
        assert_eq!(built.metadata.wasm_br.as_deref(), Some("demo_guest.wasm.br"));
        assert_eq!(built.metadata.brotli_size_bytes, Some(br_len));
        let summary = format_built_app_summary(&BuiltAppArtifact::WasmGuest {
            wasm_path: built.wasm_path.clone(),
            brotli_path: built.brotli_path.clone(),
            meta_path: built.meta_path.clone(),
            sha256: built.metadata.sha256.clone(),
            size_bytes: built.metadata.size_bytes,
            brotli_size_bytes: built.metadata.brotli_size_bytes,
            optimized: built.metadata.optimized,
        });
        assert!(summary.contains("demo_guest.wasm.br"));
    }
}

#[test]
fn a_guest_gets_every_shared_pass_and_none_that_slows_an_interpreter() {
    let passes: Vec<&str> = wasm_guest_opt_passes().collect();
    for shared in WASM_OPT_PASSES {
        assert!(passes.contains(shared), "{shared} is missing");
    }
    for slow in ["--merge-similar-functions", "-Oz", "-Os"] {
        assert!(!passes.contains(&slow), "{slow} costs speed in JavaScriptCore");
    }
}

/// The smallest module of exactly `size` bytes: a custom section fills it up.
fn wasm_of_size(size: usize) -> Vec<u8> {
    let mut wasm = b"\0asm\x01\0\0\0\0".to_vec();
    // Five bytes of section length, and a section name of no bytes.
    let payload = size - wasm.len() - 5;
    let mut length = payload;
    for at in 0..5 {
        wasm.push((length & 0x7f) as u8 | if at < 4 { 0x80 } else { 0 });
        length >>= 7;
    }
    wasm.resize(size, 0);
    wasm
}

#[test]
fn a_release_guest_above_the_limit_is_not_published() {
    let dir = tempdir().expect("tempdir");
    let src_wasm = dir.path().join("compiled.wasm");
    let out_dir = dir.path().join("out");
    let build = |size: usize, release: bool| {
        fs::write(&src_wasm, wasm_of_size(size)).expect("write wasm");
        let opts = WasmGuestPostProcessOptions {
            release,
            wasm_opt: ExternalTool::default_path("WASM_OPT", "nv-absent-wasm-opt"),
            brotli: ExternalTool::default_path("BROTLI", "nv-absent-brotli"),
        };
        post_process_wasm_guest(&src_wasm, &sample_app(false), &NvManifest::default(), &out_dir, &opts)
    };

    let error = build(MAX_GUEST_WASM_BYTES + 1, true).expect_err("above the limit");
    assert!(error.contains("1 more than a Companion accepts"), "got: {error}");
    assert!(!out_dir.join("demo_guest.wasm").exists());
    assert!(!out_dir.join(WASM_GUEST_META_FILENAME).exists());

    let full = build(MAX_GUEST_WASM_BYTES, true).expect("exactly the limit");
    assert!(full.notes.iter().any(|note| note.contains("0 are left")), "got: {:?}", full.notes);
    let small = build(1024, true).expect("a small guest");
    assert!(!small.notes.iter().any(|note| note.contains("are left")), "got: {:?}", small.notes);
    build(MAX_GUEST_WASM_BYTES + 1, false).expect("a debug guest is not optimized yet");
}
