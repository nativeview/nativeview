//! Unit tests for `--target wasm-guest` target parsing, Cargo specs, dry-run planning,
//! SHA-256 / Companion metadata emission, optional `wasm-opt` / `brotli` execution, and
//! graceful fallback when optional tools are absent.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use clap::Parser;
use nativeview_cli::manifest::NvManifest;
use tempfile::tempdir;

use super::{
    app_wasm_guest_spec, post_process_wasm_guest, WasmGuestMetadata, WasmGuestPostProcessOptions,
    WASM_GUEST_ABI_VERSION, WASM_GUEST_META_FILENAME, WASM_GUEST_META_SCHEMA_VERSION,
    WASM_OPT_PASSES,
};
use crate::build::pipeline::{
    ensure_matching_host_os, filter_platform_for_target, format_built_app_summary,
    resolve_target_and_shell, resolved_out_dir, run_build_command, run_run_command,
    AppBuildOptions, AppRunOptions, BuildTarget, BuiltAppArtifact, WASM_TARGET,
};
use crate::cargo_env::sdk::sha256_file_hex;
use crate::cargo_env::{self, AppContext};
use crate::{Cli, Commands};

fn sample_app(has_wasm_guest_feature: bool) -> AppContext {
    AppContext {
        manifest_path: PathBuf::from("/opt/demo/Cargo.toml"),
        manifest_dir: PathBuf::from("/opt/demo"),
        workspace_root: PathBuf::from("/opt/demo"),
        target_directory: PathBuf::from("/opt/demo/target"),
        package_id: "demo-guest@0.2.0".into(),
        package_name: "demo-guest".into(),
        package_version: "0.2.0".into(),
        lib_name: "demo_guest".into(),
        has_web_feature: true,
        has_wasm_guest_feature,
        has_lockfile: true,
        host_modules: vec!["camera".into(), "haptics".into()],
        path_deps: Vec::new(),
    }
}

/// Minimal valid WebAssembly module carrying a custom `name` section so `wasm-opt --strip-debug`
/// measurably strips the custom section and alters both `size_bytes` and `sha256`.
fn minimal_valid_wasm_with_custom_name_section() -> Vec<u8> {
    let mut bytes = vec![
        0x00, 0x61, 0x73, 0x6d, // \0asm magic
        0x01, 0x00, 0x00, 0x00, // version 1
        // Type section (id=1): 1 type: (param i32) -> (result i32)
        0x01, 0x06, 0x01, 0x60, 0x01, 0x7f, 0x01, 0x7f,
        // Function section (id=3): 1 func of type 0
        0x03, 0x02, 0x01, 0x00,
        // Export section (id=7): export "nv_guest_abi_info" -> func 0
        0x07, 0x15, 0x01, 0x11, b'n', b'v', b'_', b'g', b'u', b'e', b's', b't', b'_', b'a', b'b',
        b'i', b'_', b'i', b'n', b'f', b'o', 0x00, 0x00,
        // Code section (id=10): 1 body: i32.const 1; end
        0x0a, 0x06, 0x01, 0x04, 0x00, 0x41, 0x01, 0x0b,
    ];
    // Custom section (id=0): "name" section with a module-name subsection (id=0)
    let mut payload = Vec::new();
    payload.push(4);
    payload.extend_from_slice(b"name");
    let mod_name = b"demo_guest_debug_symbol_payload_for_strip_test";
    payload.push(0x00); // subsection 0 (module name)
    payload.push((mod_name.len() + 1) as u8);
    payload.push(mod_name.len() as u8);
    payload.extend_from_slice(mod_name);
    bytes.push(0x00);
    bytes.push(payload.len() as u8);
    bytes.extend_from_slice(&payload);
    bytes
}

#[test]
fn target_parsing_shell_validation_cli_and_out_dir() {
    assert_eq!(BuildTarget::parse("wasm-guest").expect("parse"), BuildTarget::WasmGuest);
    assert_eq!(BuildTarget::parse("  WASM-GUEST ").expect("case-insensitive"), BuildTarget::WasmGuest);
    assert_eq!(BuildTarget::WasmGuest.as_str(), "wasm-guest");
    assert!(!BuildTarget::WasmGuest.is_export_package());
    assert_eq!(filter_platform_for_target(BuildTarget::WasmGuest), Some(WASM_TARGET));
    assert!(ensure_matching_host_os(BuildTarget::WasmGuest).is_ok());

    let err = BuildTarget::parse("unknown-target").expect_err("unknown target error");
    assert!(err.contains("wasm-guest"), "error should list wasm-guest: {err}");

    let manifest = NvManifest::default();
    assert_eq!(
        resolve_target_and_shell(Some("wasm-guest"), None, &manifest).expect("resolve"),
        (BuildTarget::WasmGuest, None)
    );
    let shell_err = resolve_target_and_shell(Some("wasm-guest"), Some("skia"), &manifest)
        .expect_err("must reject --shell with wasm-guest");
    assert!(shell_err.contains("not applicable for --target wasm-guest"), "got: {shell_err}");

    let out = resolved_out_dir(
        Path::new("/opt/nv/target"),
        "demo_guest",
        BuildTarget::WasmGuest,
        None,
        None,
        Path::new("/opt/nv"),
    );
    assert_eq!(out, PathBuf::from("/opt/nv/target/nv-apps/demo_guest/wasm-guest"));

    match Cli::try_parse_from([
        "nv",
        "build",
        "-p",
        "nativeview-docs-site",
        "-t",
        "wasm-guest",
        "--release",
        "--dry-run",
    ])
    .expect("CLI parses nv build -t wasm-guest")
    .command
    {
        Commands::Build { package, target, release, dry_run, .. } => {
            assert_eq!(package.as_deref(), Some("nativeview-docs-site"));
            assert_eq!(target.as_deref(), Some("wasm-guest"));
            assert!(release);
            assert!(dry_run);
        }
        _ => panic!("expected Commands::Build"),
    }
}

#[test]
fn cargo_spec_strips_default_features_sets_release_profile_env_and_never_enables_web() {
    // Package without an explicit `wasm-guest` feature: `--no-default-features` only.
    let app_plain = sample_app(false);
    let dbg_spec = app_wasm_guest_spec(&app_plain, false);
    assert_eq!(dbg_spec.target_triple.as_deref(), Some(WASM_TARGET));
    assert!(dbg_spec.no_default_features);
    assert!(dbg_spec.features.is_empty());
    assert!(!dbg_spec.release);
    assert!(dbg_spec.env.is_empty());
    let dbg_args = dbg_spec.cargo_args();
    assert!(dbg_args.contains(&"--no-default-features".to_owned()));
    assert!(!dbg_args.contains(&"--features".to_owned()));
    assert!(!dbg_args.iter().any(|a| a == "web" || a == "web-dom"));

    // Release build applies the `wasm-size` profile overrides including `strip = "debuginfo"`.
    let rel_spec = app_wasm_guest_spec(&app_plain, true);
    assert!(rel_spec.release);
    assert_eq!(rel_spec.env.get("CARGO_PROFILE_RELEASE_OPT_LEVEL").map(String::as_str), Some("z"));
    assert_eq!(rel_spec.env.get("CARGO_PROFILE_RELEASE_LTO").map(String::as_str), Some("fat"));
    assert_eq!(rel_spec.env.get("CARGO_PROFILE_RELEASE_CODEGEN_UNITS").map(String::as_str), Some("1"));
    assert_eq!(rel_spec.env.get("CARGO_PROFILE_RELEASE_PANIC").map(String::as_str), Some("abort"));
    assert_eq!(rel_spec.env.get("CARGO_PROFILE_RELEASE_STRIP").map(String::as_str), Some("debuginfo"));

    // Package with explicit `[features] wasm-guest`: passes `--no-default-features --features wasm-guest`.
    let app_feat = sample_app(true);
    let feat_args = app_wasm_guest_spec(&app_feat, true).cargo_args();
    assert!(feat_args.contains(&"--no-default-features".to_owned()));
    assert!(feat_args.contains(&"--features".to_owned()));
    assert!(feat_args.contains(&"wasm-guest".to_owned()));
    assert!(!feat_args.iter().any(|a| a == "web" || a == "web-dom"));
}

#[test]
fn dry_run_plan_and_nv_run_rejection_on_real_workspace_apps() {
    let root = cargo_env::find_workspace_root();
    let scene_dir = root.join("packages/modules/app-scene/example");

    let rel_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            target: Some("wasm-guest".into()),
            release: true,
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("wasm-guest release dry-run");
    assert!(rel_plan.contains("target:   wasm-guest"), "plan:\n{rel_plan}");
    assert!(rel_plan.contains("--target wasm32-unknown-unknown"), "plan:\n{rel_plan}");
    assert!(rel_plan.contains("--no-default-features"), "plan:\n{rel_plan}");
    assert!(!rel_plan.contains("--features web"), "plan must not enable web feature:\n{rel_plan}");
    assert!(rel_plan.contains("STRIP=debuginfo"), "plan:\n{rel_plan}");
    assert!(rel_plan.contains("wasm-opt --strip-debug"), "plan:\n{rel_plan}");
    assert!(rel_plan.contains("brotli -q 11"), "plan:\n{rel_plan}");
    assert!(rel_plan.contains(WASM_GUEST_META_FILENAME), "plan:\n{rel_plan}");
    assert!(rel_plan.contains("guest_abi_version=1"), "plan:\n{rel_plan}");

    let dbg_plan = run_build_command(
        AppBuildOptions {
            package: Some("nativeview-example-kitchen-sink".into()),
            target: Some("wasm-guest".into()),
            release: false,
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("kitchen-sink wasm-guest debug dry-run");
    assert!(dbg_plan.contains("skip (debug build; pass --release to run wasm-opt)"), "plan:\n{dbg_plan}");
    assert!(dbg_plan.contains("nativeview_example_kitchen_sink.wasm"), "plan:\n{dbg_plan}");

    let run_err = run_run_command(
        AppRunOptions {
            app_path: Some(scene_dir),
            target: Some("wasm-guest".into()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect_err("nv run -t wasm-guest must return actionable error");
    assert!(run_err.contains("nv build --target wasm-guest"), "got: {run_err}");
}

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
        wasm_opt_bin: "nv-nonexistent-wasm-opt-binary-xyz".into(),
        brotli_bin: "nv-nonexistent-brotli-binary-xyz".into(),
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
    assert_eq!(built.metadata.guest_abi_version, WASM_GUEST_ABI_VERSION);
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
            wasm_opt_bin: "wasm-opt".into(),
            brotli_bin: "brotli".into(),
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
    let has_wasm_opt = Command::new("wasm-opt").arg("--version").output().is_ok_and(|o| o.status.success());
    let has_brotli = Command::new("brotli").arg("--version").output().is_ok_and(|o| o.status.success());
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
        wasm_opt_bin: if has_wasm_opt { "wasm-opt".into() } else { "nv-absent-wasm-opt".into() },
        brotli_bin: if has_brotli { "brotli".into() } else { "nv-absent-brotli".into() },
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
        assert!(WASM_OPT_PASSES.contains(&"--strip-debug"));

        // Corrupt wasm must fail loudly when wasm-opt IS present (never silently ship bad bytes).
        let bad_wasm = dir.path().join("corrupt.wasm");
        fs::write(&bad_wasm, b"not-a-valid-wasm-binary").expect("write bad wasm");
        let err = post_process_wasm_guest(&bad_wasm, &app, &manifest, &dir.path().join("bad-out"), &opts)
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
