//! Unit tests for `--target wasm-guest` target parsing, Cargo specs, dry-run planning,
//! SHA-256 / Companion metadata emission, optional `wasm-opt` / `brotli` execution, and
//! graceful fallback when optional tools are absent.

use std::fs;
use std::path::{Path, PathBuf};

use clap::Parser;
use nativeview_abi::NV_GUEST_ABI_VERSION;
use nativeview_cli::manifest::{LinkMode, NvManifest};
use tempfile::tempdir;

use super::{
    app_wasm_guest_spec, app_wasm_guest_spec_with_env, post_process_wasm_guest, safe_cli_path,
    validate_lib_name, ExternalTool, WasmGuestMetadata, WasmGuestPostProcessOptions,
    WASM_GUEST_FEATURE, WASM_GUEST_INITIAL_MEMORY_FLAG, WASM_GUEST_META_FILENAME,
};
use crate::build::options::WASM_TARGET_RUSTFLAGS_ENV;
use crate::build::apple::ios_device::IosDeviceBuildOptions;
use crate::build::pipeline::{
    ensure_matching_host_os, filter_platform_for_target, resolve_target_and_shell,
    resolved_out_dir, run_build_command, run_run_command, AppBuildOptions, AppRunOptions,
    BuildTarget, ResolvedBuildPlan, WASM_TARGET,
};
use crate::build::plan_format::format_app_plan;
use crate::build::signing::SigningCliArgs;
use crate::cargo_env::{
    self, resolve_app_and_optional_sdk_with_features, AppContext, AppMetadataFeatures,
    AppSelector, BuildProfile,
};
use crate::{Cli, Commands};

pub(super) fn sample_app(has_wasm_guest_feature: bool) -> AppContext {
    AppContext {
        manifest_path: PathBuf::from("/opt/demo/Cargo.toml"),
        manifest_dir: PathBuf::from("/opt/demo"),
        workspace_root: PathBuf::from("/opt/demo"),
        target_directory: PathBuf::from("/opt/demo/target"),
        package_id: "demo-guest@0.2.0".into(),
        package_name: "demo-guest".into(),
        package_version: "0.2.0".into(),
        lib_name: "demo_guest".into(),
        has_rlib: false,
        has_web_feature: true,
        has_wasm_guest_feature,
        dev_features: Vec::new(),
        dev_feature_packages: Vec::new(),
        has_lockfile: true,
        host_modules: vec!["camera".into(), "haptics".into()],
        module_permissions: Vec::new(),
        path_deps: Vec::new(),
        library_roots: Vec::new(),
    }
}

/// Minimal valid WebAssembly module carrying a custom `name` section so `wasm-opt --strip-debug`
/// measurably strips the custom section and alters both `size_bytes` and `sha256`.
pub(super) fn minimal_valid_wasm_with_custom_name_section() -> Vec<u8> {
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
        Commands::Build(crate::BuildArgs { package, target, release, dry_run, .. }) => {
            assert_eq!(package.as_deref(), Some("nativeview-docs-site"));
            assert_eq!(target.as_deref(), Some("wasm-guest"));
            assert!(release);
            assert!(dry_run);
        }
        _ => panic!("expected Commands::Build"),
    }
}

#[test]
fn cargo_spec_strips_default_features_uses_nv_size_profile_and_never_enables_web() {
    // Package without an explicit `wasm-guest` feature: `--no-default-features` only.
    let app_plain = sample_app(false);
    let dbg_spec = app_wasm_guest_spec_with_env(&app_plain, BuildProfile::Debug, &[], None, None);
    assert_eq!(dbg_spec.target_triple.as_deref(), Some(WASM_TARGET));
    assert!(dbg_spec.no_default_features);
    assert!(dbg_spec.features.is_empty());
    assert_eq!(dbg_spec.profile, BuildProfile::Debug);
    assert_eq!(
        dbg_spec.env.get(WASM_TARGET_RUSTFLAGS_ENV).map(String::as_str),
        Some(WASM_GUEST_INITIAL_MEMORY_FLAG)
    );
    assert!(!dbg_spec.env.contains_key("RUSTFLAGS"));
    let dbg_args = dbg_spec.cargo_args();
    assert!(dbg_args.contains(&"--no-default-features".to_owned()));
    assert!(!dbg_args.contains(&"--features".to_owned()));
    assert!(!dbg_args.iter().any(|a| a == "web" || a == "web-dom"));

    // Preserves existing target/global RUSTFLAGS and never duplicates `--initial-memory`.
    let merged = app_wasm_guest_spec_with_env(
        &app_plain,
        BuildProfile::NvSize,
        &[],
        Some("-C target-feature=+simd128"),
        Some("-D warnings"),
    );
    assert_eq!(
        merged.env.get(WASM_TARGET_RUSTFLAGS_ENV).map(String::as_str),
        Some("-C target-feature=+simd128 -C link-arg=--initial-memory=16777216")
    );
    assert_eq!(
        merged.env.get("RUSTFLAGS").map(String::as_str),
        Some("-D warnings -C link-arg=--initial-memory=16777216")
    );
    let custom_mem = app_wasm_guest_spec_with_env(
        &app_plain,
        BuildProfile::NvSize,
        &[],
        Some("-C link-arg=--initial-memory=33554432"),
        None,
    );
    assert_eq!(
        custom_mem.env.get(WASM_TARGET_RUSTFLAGS_ENV).map(String::as_str),
        Some("-C link-arg=--initial-memory=33554432")
    );

    // Release build uses `BuildProfile::NvSize` with `strip="debuginfo"` for wasm32 so
    // `target/wasm32-unknown-unknown/release/` is never invalidated and `target_features` stays intact.
    let size_spec = app_wasm_guest_spec(&app_plain, BuildProfile::NvSize, &[]);
    assert_eq!(size_spec.profile, BuildProfile::NvSize);
    assert_eq!(size_spec.output_dir_profile_name(), "nv-size");
    let size_args = size_spec.cargo_args();
    assert!(size_args.windows(2).any(|w| w == ["--profile", "nv-size"]));
    assert!(size_args.contains(&"profile.nv-size.opt-level=\"z\"".to_owned()));
    assert!(size_args.contains(&"profile.nv-size.lto=\"fat\"".to_owned()));
    assert!(size_args.contains(&"profile.nv-size.codegen-units=1".to_owned()));
    assert!(size_args.contains(&"profile.nv-size.panic=\"abort\"".to_owned()));
    assert!(size_args.contains(&"profile.nv-size.strip=\"debuginfo\"".to_owned()));

    // Package with explicit `[features] wasm-guest`: passes `--no-default-features --features wasm-guest`.
    let app_feat = sample_app(true);
    let feat_args = app_wasm_guest_spec(&app_feat, BuildProfile::NvSize, &[]).cargo_args();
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
    assert!(rel_plan.contains("profile:  nv-size"), "plan:\n{rel_plan}");
    assert!(rel_plan.contains("profile.nv-size.strip=\"debuginfo\""), "plan:\n{rel_plan}");
    assert!(rel_plan.contains("wasm-opt --strip-debug"), "plan:\n{rel_plan}");
    assert!(rel_plan.contains("brotli -q 11"), "plan:\n{rel_plan}");
    assert!(rel_plan.contains(WASM_GUEST_META_FILENAME), "plan:\n{rel_plan}");
    assert!(
        rel_plan.contains(&format!("guest_abi_version={NV_GUEST_ABI_VERSION}")),
        "plan:\n{rel_plan}"
    );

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
    assert!(dbg_plan.contains("--no-default-features --features wasm-guest"), "plan:\n{dbg_plan}");
    assert!(dbg_plan.contains("nativeview_example_kitchen_sink.wasm"), "plan:\n{dbg_plan}");

    let docs_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(root.join("examples/nativeview-docs-site")),
            target: Some("wasm-guest".into()),
            release: true,
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("docs-site wasm-guest release dry-run");
    assert!(docs_plan.contains("--no-default-features --features wasm-guest"), "plan:\n{docs_plan}");
    assert!(!docs_plan.contains("--features web"), "docs-site guest must not enable web:\n{docs_plan}");
    assert!(docs_plan.contains("nativeview_docs_site_cdylib.wasm"), "plan:\n{docs_plan}");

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

#[cfg(unix)]
fn write_executable_script(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::write(path, body).expect("write script");
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).expect("chmod +x");
}

#[test]
fn brotli_failure_leaves_no_torn_outputs_and_propagates_stale_br_remove_error() {
    let dir = tempdir().expect("tempdir");
    let src_wasm = dir.path().join("v2.wasm");
    fs::write(&src_wasm, minimal_valid_wasm_with_custom_name_section()).expect("write v2 wasm");
    let app = sample_app(false);
    let manifest = NvManifest::default();

    #[cfg(unix)]
    {
        let fail_brotli = dir.path().join("fail-brotli.sh");
        write_executable_script(&fail_brotli, "#!/bin/sh\necho 'brotli exploded' >&2\nexit 1\n");
        let opts = WasmGuestPostProcessOptions {
            release: true,
            wasm_opt: ExternalTool::default_path("WASM_OPT", "nv-absent-wasm-opt"),
            brotli: ExternalTool::explicit_override("BROTLI", fail_brotli.to_str().unwrap()),
        };

        // Pre-populated output dir must remain completely untouched (zero tearing, zero temp files).
        let out_dir = dir.path().join("existing-out");
        fs::create_dir_all(&out_dir).expect("create out_dir");
        fs::write(out_dir.join("demo_guest.wasm"), b"v1-wasm").expect("seed v1 wasm");
        fs::write(out_dir.join("demo_guest.wasm.br"), b"v1-br").expect("seed v1 br");
        fs::write(out_dir.join(WASM_GUEST_META_FILENAME), b"v1-meta").expect("seed v1 meta");

        let err = post_process_wasm_guest(&src_wasm, &app, &manifest, &out_dir, &opts)
            .expect_err("non-zero brotli exit must fail");
        assert!(err.contains("brotli exploded"), "got: {err}");
        assert_eq!(fs::read(out_dir.join("demo_guest.wasm")).unwrap(), b"v1-wasm");
        assert_eq!(fs::read(out_dir.join("demo_guest.wasm.br")).unwrap(), b"v1-br");
        assert_eq!(fs::read(out_dir.join(WASM_GUEST_META_FILENAME)).unwrap(), b"v1-meta");
        let entries: Vec<_> = fs::read_dir(&out_dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(entries.len(), 3, "no temp files should remain: {entries:?}");

        // Fresh output dir must have zero published or temporary artifacts on brotli failure.
        let fresh_out = dir.path().join("fresh-out");
        let err2 = post_process_wasm_guest(&src_wasm, &app, &manifest, &fresh_out, &opts)
            .expect_err("non-zero brotli exit must fail on fresh dir");
        assert!(err2.contains("brotli exploded"), "got: {err2}");
        assert!(!fresh_out.join("demo_guest.wasm").exists());
        assert!(!fresh_out.join("demo_guest.wasm.br").exists());
        assert!(!fresh_out.join(WASM_GUEST_META_FILENAME).exists());
        assert_eq!(fs::read_dir(&fresh_out).unwrap().count(), 0);
    }

    // Non-NotFound error removing stale `.wasm.br` (e.g., directory blocking file) must propagate.
    let blocked_out = dir.path().join("blocked-out");
    fs::create_dir_all(blocked_out.join("demo_guest.wasm.br")).expect("create blocking dir");
    let dbg_opts = WasmGuestPostProcessOptions {
        release: false,
        wasm_opt: ExternalTool::default_path("WASM_OPT", "wasm-opt"),
        brotli: ExternalTool::default_path("BROTLI", "brotli"),
    };
    let rm_err = post_process_wasm_guest(&src_wasm, &app, &manifest, &blocked_out, &dbg_opts)
        .expect_err("non-NotFound remove_file failure must propagate");
    assert!(rm_err.contains("failed to remove stale"), "got: {rm_err}");
    assert!(!blocked_out.join("demo_guest.wasm").exists(), "wasm_out must stay untouched on stale-br error");
}

#[test]
fn metadata_json_escapes_special_characters_and_round_trips() {
    let dir = tempdir().expect("tempdir");
    let src_wasm = dir.path().join("special.wasm");
    fs::write(&src_wasm, minimal_valid_wasm_with_custom_name_section()).expect("write wasm");
    let mut app = sample_app(false);
    app.host_modules = vec!["mod\"quoted".into(), "mod\\slash".into()];
    let mut manifest = NvManifest::default();
    manifest.app.name = Some("Demo \"Guest\" \\ line1\n\tline2 🚀".into());
    manifest.app.id = Some("org.nv.\"quoted\"\\id".into());

    let out_dir = dir.path().join("special-out");
    let opts = WasmGuestPostProcessOptions {
        release: false,
        wasm_opt: ExternalTool::default_path("WASM_OPT", "wasm-opt"),
        brotli: ExternalTool::default_path("BROTLI", "brotli"),
    };
    let built = post_process_wasm_guest(&src_wasm, &app, &manifest, &out_dir, &opts)
        .expect("special-char metadata post-process");
    let raw_json = fs::read_to_string(&built.meta_path).expect("read json");
    assert!(raw_json.contains("\\\"Guest\\\""), "expected escaped quotes in:\n{raw_json}");
    assert!(raw_json.contains("\\\\ line1\\n\\tline2"), "expected escaped backslash/newline/tab:\n{raw_json}");
    let parsed: WasmGuestMetadata = serde_json::from_str(&raw_json).expect("valid JSON round-trip");
    assert_eq!(parsed, built.metadata);
    assert_eq!(parsed.name, "Demo \"Guest\" \\ line1\n\tline2 🚀");
    assert_eq!(parsed.app_id, "org.nv.\"quoted\"\\id");
}

#[test]
fn explicit_tool_override_not_found_fails_loudly_and_validates_paths_and_lib_name() {
    assert!(!ExternalTool::from_env_value("WASM_OPT", "wasm-opt", None).explicit);
    assert!(!ExternalTool::from_env_value("WASM_OPT", "wasm-opt", Some("  ")).explicit);
    let custom = ExternalTool::from_env_value("WASM_OPT", "wasm-opt", Some(" /opt/wasm-opt "));
    assert!(custom.explicit);
    assert_eq!(custom.bin, "/opt/wasm-opt");

    for bad in ["", ".", "..", "../escape", "a/b", "a\\b", "foo..bar", "bad\0name"] {
        assert!(validate_lib_name(bad).is_err(), "expected rejection for lib_name={bad:?}");
    }
    assert!(validate_lib_name("demo_guest").is_ok());

    assert_eq!(safe_cli_path(Path::new("-out/file.wasm")), PathBuf::from("./-out/file.wasm"));
    assert_eq!(safe_cli_path(Path::new("out/file.wasm")), PathBuf::from("out/file.wasm"));
    assert_eq!(safe_cli_path(Path::new("/abs/-file.wasm")), PathBuf::from("/abs/-file.wasm"));

    let dir = tempdir().expect("tempdir");
    let src_wasm = dir.path().join("in.wasm");
    fs::write(&src_wasm, minimal_valid_wasm_with_custom_name_section()).expect("write wasm");
    let app = sample_app(false);
    let manifest = NvManifest::default();

    // Explicit WASM_OPT override NotFound must fail loudly.
    let err_opt = post_process_wasm_guest(
        &src_wasm,
        &app,
        &manifest,
        &dir.path().join("out-opt"),
        &WasmGuestPostProcessOptions {
            release: true,
            wasm_opt: ExternalTool::explicit_override("WASM_OPT", "/no/such/wasm-opt"),
            brotli: ExternalTool::default_path("BROTLI", "nv-absent-brotli"),
        },
    )
    .expect_err("explicit WASM_OPT NotFound must fail");
    assert!(err_opt.contains("WASM_OPT='/no/such/wasm-opt'"), "got: {err_opt}");

    // Explicit BROTLI override NotFound must fail loudly and leave no torn wasm_out.
    let out_br = dir.path().join("out-br");
    let err_br = post_process_wasm_guest(
        &src_wasm,
        &app,
        &manifest,
        &out_br,
        &WasmGuestPostProcessOptions {
            release: true,
            wasm_opt: ExternalTool::default_path("WASM_OPT", "nv-absent-wasm-opt"),
            brotli: ExternalTool::explicit_override("BROTLI", "/no/such/brotli"),
        },
    )
    .expect_err("explicit BROTLI NotFound must fail");
    assert!(err_br.contains("BROTLI='/no/such/brotli'"), "got: {err_br}");
    assert!(!out_br.join("demo_guest.wasm").exists(), "no torn wasm_out on explicit BROTLI error");

    // Invalid lib_name rejected before writing anything.
    let mut bad_app = sample_app(false);
    bad_app.lib_name = "../escape".into();
    let bad_err = post_process_wasm_guest(
        &src_wasm,
        &bad_app,
        &manifest,
        &dir.path().join("out-bad-lib"),
        &WasmGuestPostProcessOptions::from_env(false),
    )
    .expect_err("path-traversal lib_name must fail");
    assert!(bad_err.contains("invalid guest lib_name"), "got: {bad_err}");

    #[cfg(unix)]
    {
        // Verify brotli receives `--` before the input path.
        let argv_log = dir.path().join("brotli-argv.txt");
        let stub_brotli = dir.path().join("stub-brotli.sh");
        write_executable_script(
            &stub_brotli,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"{}\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"-o\" ]; then out=\"$2\"; shift 2; continue; fi\n  shift\ndone\nprintf 'br' > \"$out\"\n",
                argv_log.display()
            ),
        );
        let built = post_process_wasm_guest(
            &src_wasm,
            &app,
            &manifest,
            &dir.path().join("out-argv"),
            &WasmGuestPostProcessOptions {
                release: true,
                wasm_opt: ExternalTool::default_path("WASM_OPT", "nv-absent-wasm-opt"),
                brotli: ExternalTool::explicit_override("BROTLI", stub_brotli.to_str().unwrap()),
            },
        )
        .expect("stub brotli succeeds");
        assert!(built.brotli_path.is_some());
        let argv: Vec<String> =
            fs::read_to_string(&argv_log).unwrap().lines().map(str::to_owned).collect();
        assert_eq!(argv.get(argv.len().saturating_sub(2)).map(String::as_str), Some("--"));
    }
}

#[test]
fn standalone_crate_resolution_without_lockfile_uses_guest_features_for_required_modules() {
    let dir = tempdir().expect("tempdir");
    let default_mod = dir.path().join("mod-default");
    let guest_mod = dir.path().join("mod-guest");
    let app_dir = dir.path().join("standalone-guest");
    for d in [&default_mod, &guest_mod, &app_dir] {
        fs::create_dir_all(d.join("src")).expect("create crate src");
        fs::write(d.join("src/lib.rs"), "").expect("write lib.rs");
    }
    fs::write(
        default_mod.join("Cargo.toml"),
        "[package]\nname = \"mod-default\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.nativeview]\nhost_module = \"camera\"\n",
    )
    .expect("write mod-default");
    fs::write(
        guest_mod.join("Cargo.toml"),
        "[package]\nname = \"mod-guest\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.nativeview]\nhost_module = \"haptics\"\n",
    )
    .expect("write mod-guest");
    fs::write(
        app_dir.join("Cargo.toml"),
        "[package]\nname = \"standalone-guest\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[features]\ndefault = [\"dep:mod-default\"]\nwasm-guest = [\"dep:mod-guest\"]\n\n[dependencies]\nmod-default = { path = \"../mod-default\", optional = true }\nmod-guest = { path = \"../mod-guest\", optional = true }\n",
    )
    .expect("write standalone-guest Cargo.toml");

    let selector = AppSelector { app_path: Some(app_dir.clone()), package: None };
    let (app, _sdk) = resolve_app_and_optional_sdk_with_features(
        &selector,
        None,
        &app_dir,
        Some(WASM_TARGET),
        AppMetadataFeatures::NoDefaultWithOptional(WASM_GUEST_FEATURE),
    )
    .expect("resolve standalone guest crate");
    assert!(!app.has_lockfile, "standalone crate without Cargo.lock must set has_lockfile = false");
    assert!(app.has_wasm_guest_feature, "must detect [features] wasm-guest");
    assert_eq!(
        app.host_modules,
        vec!["haptics"],
        "guest metadata must exclude default feature's camera and include wasm-guest's haptics"
    );

    let spec = app_wasm_guest_spec(&app, BuildProfile::NvSize, &[]);
    assert!(!spec.locked);
    assert!(spec.no_default_features);
    assert_eq!(spec.features, vec![WASM_GUEST_FEATURE]);
    let cargo_args = spec.cargo_args();
    assert!(!cargo_args.contains(&"--locked".to_owned()));

    // Dry-run plan with `sdk_root = None` renders standalone wasm-guest without requiring an SDK.
    let manifest = NvManifest::default();
    let plan = ResolvedBuildPlan {
        target: BuildTarget::WasmGuest,
        shell: None,
        web_engine: nativeview_cli::manifest::WebEngine::Wasm,
        out_dir: app.target_directory.join("nv-apps/standalone_guest/wasm-guest"),
        release: true,
        profile: BuildProfile::NvSize,
        clip_profile: None,
        wire_enabled: false,
        link_mode: LinkMode::Auto,
        static_link: false,
        no_default_features: false,
        features: Vec::new(),
        clip_crate: None,
        companion: false,
        dmg: false,
        signing: SigningCliArgs::default(),
    };
    let rendered = format_app_plan(&app, None, &manifest, &plan, None, &IosDeviceBuildOptions::default())
        .expect("format plan with sdk_root = None");
    assert!(rendered.contains("<none (standalone wasm-guest)>"), "plan:\n{rendered}");
    assert!(rendered.contains("modules:  haptics"), "plan:\n{rendered}");
    assert!(!rendered.contains("camera"), "plan must not leak default-feature module:\n{rendered}");
    assert!(!rendered.contains("--locked"), "plan:\n{rendered}");

    // End-to-end `run_build_command --dry-run` wires guest-feature metadata through `prepare_build_plan`.
    let cli_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir),
            target: Some("wasm-guest".into()),
            release: true,
            dry_run: true,
            ..Default::default()
        },
        dir.path(),
    )
    .expect("run_build_command dry-run on standalone crate");
    assert!(cli_plan.contains("modules:  haptics"), "plan:\n{cli_plan}");
    assert!(!cli_plan.contains("camera"), "plan:\n{cli_plan}");
    assert!(cli_plan.contains("--no-default-features --features wasm-guest"), "plan:\n{cli_plan}");

    // Standalone crate WITHOUT `[features] wasm-guest`: `--no-default-features` excludes `camera`.
    let plain_dir = dir.path().join("plain-guest");
    fs::create_dir_all(plain_dir.join("src")).expect("create plain src");
    fs::write(plain_dir.join("src/lib.rs"), "").expect("write plain lib.rs");
    fs::write(
        plain_dir.join("Cargo.toml"),
        "[package]\nname = \"plain-guest\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[features]\ndefault = [\"dep:mod-default\"]\n\n[dependencies]\nmod-default = { path = \"../mod-default\", optional = true }\n",
    )
    .expect("write plain Cargo.toml");
    let (plain_app, _) = resolve_app_and_optional_sdk_with_features(
        &AppSelector { app_path: Some(plain_dir), package: None },
        None,
        dir.path(),
        Some(WASM_TARGET),
        AppMetadataFeatures::NoDefaultWithOptional(WASM_GUEST_FEATURE),
    )
    .expect("resolve plain standalone crate");
    assert!(!plain_app.has_lockfile);
    assert!(!plain_app.has_wasm_guest_feature);
    assert!(plain_app.host_modules.is_empty(), "got: {:?}", plain_app.host_modules);
}
