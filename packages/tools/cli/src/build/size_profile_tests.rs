//! Unit tests for Phase 1: configurable `wire` feature, feature-scoped `-DNV_MODULES`
//! auto-pruning, isolated CMake cache keys, `BuildProfile::NvSize`, `MinSizeRel` + linker
//! dead-strip flags, and CLI flag parsing.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use clap::Parser;
use nativeview_cli::manifest::{AppSection, SizeProfileMode, WireMode};
use tempfile::tempdir;

use super::android::bundle::{
    android_app_cdylib_spec, android_cmake_configure_args, android_runtime_spec_for_target,
    android_shell_cache_dir, ANDROID_JNI_CMAKE_DIR,
};
use super::android::tools::NinjaLocation;
use super::apple::ios_bundle::{
    ios_runtime_staticlib_spec, ios_sim_app_cdylib_spec, ios_sim_cmake_configure_args,
    ios_sim_host_cache_dir, IOS_SIM_RUST_TARGET,
};
use super::apple::ios_device::{
    ios_device_app_cdylib_spec, ios_static_host_cache_dir, ios_static_host_cmake_configure_args,
};
use super::apple::xcode_proj::render_pbxproj;
use super::apple::xcode_script::IosXcodeProjectSpec;
use super::host_cache::{
    cmake_build_args, cmake_build_type, cmake_configure_args, host_cache_dir, host_variant_suffix,
    locate_cmake_shell_binary, prebuild_runtime_spec, HostShell,
};
use super::options::{
    app_cdylib_spec, metadata_features_for_build, normalize_cli_features, resolve_build_profile,
    resolve_wire_enabled, AppFeatureSelection, BuildProfileCliArgs,
};
use super::pipeline::{run_build_command, run_run_command, AppBuildOptions, AppRunOptions, BuildTarget};
use crate::cargo_env::{
    self, resolve_app_and_optional_sdk_with_features, AppContext, AppMetadataFeatures,
    AppSelector, ArtifactKind, BuildArtifactSpec, BuildProfile,
};
use crate::{Cli, Commands};

fn sample_app() -> AppContext {
    AppContext {
        manifest_path: PathBuf::from("/opt/demo/Cargo.toml"),
        manifest_dir: PathBuf::from("/opt/demo"),
        workspace_root: PathBuf::from("/opt/demo"),
        target_directory: PathBuf::from("/opt/demo/target"),
        package_id: "demo@0.1.0".into(),
        package_name: "demo".into(),
        package_version: "0.1.0".into(),
        lib_name: "demo".into(),
        has_rlib: false,
        has_web_feature: true,
        has_wasm_guest_feature: false,
        dev_features: Vec::new(),
        dev_feature_packages: Vec::new(),
        has_lockfile: true,
        host_modules: vec!["camera".into()],
        module_permissions: Vec::new(),
        path_deps: Vec::new(),
        library_roots: Vec::new(),
    }
}

#[test]
fn cli_parses_features_no_default_wire_and_size_opt_on_build_and_run() {
    match Cli::try_parse_from([
        "nv",
        "build",
        "--release",
        "--features",
        "foo,bar",
        "--features",
        "baz",
        "--no-default-features",
        "--wire",
        "off",
        "--size-opt",
        "--dry-run",
    ])
    .expect("parse nv build flags")
    .command
    {
        Commands::Build(crate::BuildArgs { release, dry_run, profile_args, .. }) => {
            assert!(release);
            assert!(dry_run);
            assert_eq!(profile_args.features, vec!["foo", "bar", "baz"]);
            assert!(profile_args.no_default_features);
            assert_eq!(profile_args.wire.as_deref(), Some("off"));
            assert!(profile_args.size_opt);
        }
        _ => panic!("expected Commands::Build"),
    }

    match Cli::try_parse_from([
        "nv",
        "run",
        "--release",
        "--features",
        "alpha,beta",
        "--no-default-features",
        "--wire",
        "on",
        "--size-opt",
        "--dry-run",
    ])
    .expect("parse nv run flags")
    .command
    {
        Commands::Run(crate::RunArgs { release, dry_run, profile_args, .. }) => {
            assert!(release);
            assert!(dry_run);
            assert_eq!(profile_args.features, vec!["alpha", "beta"]);
            assert!(profile_args.no_default_features);
            assert_eq!(profile_args.wire.as_deref(), Some("on"));
            assert!(profile_args.size_opt);
        }
        _ => panic!("expected Commands::Run"),
    }

    assert_eq!(
        normalize_cli_features(&[" a , b ".into(), "b,c".into(), "".into(), "a".into()]),
        vec!["a", "b", "c"]
    );
}

#[test]
fn wire_mode_and_size_profile_resolution_cover_all_targets_and_overrides() {
    // WireMode::Auto: enabled in debug or pair/dev; disabled in standalone release.
    assert!(resolve_wire_enabled(None, WireMode::Auto, false, false).unwrap());
    assert!(resolve_wire_enabled(None, WireMode::Auto, true, true).unwrap());
    assert!(!resolve_wire_enabled(None, WireMode::Auto, true, false).unwrap());
    // CLI `--wire` overrides manifest `[build].wire`.
    assert!(resolve_wire_enabled(Some("on"), WireMode::Disabled, true, false).unwrap());
    assert!(!resolve_wire_enabled(Some("off"), WireMode::Enabled, false, true).unwrap());
    assert!(!resolve_wire_enabled(Some("auto"), WireMode::Enabled, true, false).unwrap());
    assert!(resolve_wire_enabled(Some("bogus"), WireMode::Auto, false, false).is_err());

    // SizeProfileMode::Auto: wasm-guest & ios-clip release -> NvSize, other targets release -> Release.
    assert_eq!(
        resolve_build_profile(true, false, SizeProfileMode::Auto, BuildTarget::WasmGuest, false),
        BuildProfile::NvSize
    );
    assert_eq!(
        resolve_build_profile(true, false, SizeProfileMode::Auto, BuildTarget::Ios, true),
        BuildProfile::NvSize
    );
    assert_eq!(
        resolve_build_profile(false, false, SizeProfileMode::Auto, BuildTarget::WasmGuest, false),
        BuildProfile::Debug
    );
    assert_eq!(
        resolve_build_profile(true, false, SizeProfileMode::Auto, BuildTarget::Macos, false),
        BuildProfile::Release
    );
    // `--size-opt` forces NvSize on any release build (even over `[build].size_profile = "release"`).
    assert_eq!(
        resolve_build_profile(true, true, SizeProfileMode::Release, BuildTarget::Macos, false),
        BuildProfile::NvSize
    );
    // Debug stays Debug even when `[build].size_profile = "min-size"` or `--size-opt` is set.
    assert_eq!(
        resolve_build_profile(false, true, SizeProfileMode::MinSize, BuildTarget::Macos, false),
        BuildProfile::Debug
    );
    assert_eq!(
        resolve_build_profile(true, false, SizeProfileMode::MinSize, BuildTarget::Ios, false),
        BuildProfile::NvSize
    );

    assert_eq!(
        metadata_features_for_build(BuildTarget::Macos, false, &[]),
        AppMetadataFeatures::Default
    );
    assert_eq!(
        metadata_features_for_build(BuildTarget::Macos, true, &["cam".into()]),
        AppMetadataFeatures::Explicit {
            no_default_features: true,
            features: vec!["cam".into()],
        }
    );
}

#[test]
fn build_profile_nv_size_cargo_args_and_output_dir_names() {
    let base = |profile: BuildProfile, triple: Option<&str>| BuildArtifactSpec {
        manifest_path: Some(PathBuf::from("/opt/nv/Cargo.toml")),
        working_dir: PathBuf::from("/opt/nv"),
        package: "nativeview-runtime".into(),
        package_id: String::new(),
        artifact_name: "nv_runtime".into(),
        kind: ArtifactKind::Staticlib,
        crate_type_override: Some("staticlib"),
        target_triple: triple.map(str::to_owned),
        no_default_features: true,
        features: Vec::new(),
        profile,
        custom_profile: None,
        locked: true,
        target_dir: Some(PathBuf::from("/opt/nv/target")),
        env: BTreeMap::new(),
        expected_suffix: ".a".into(),
    };

    assert_eq!(base(BuildProfile::Debug, None).output_dir_profile_name(), "debug");
    assert_eq!(base(BuildProfile::Release, None).output_dir_profile_name(), "release");

    let native_size = base(BuildProfile::NvSize, None);
    assert_eq!(native_size.output_dir_profile_name(), "nv-size");
    let native_args = native_size.cargo_args();
    assert!(native_args.windows(2).any(|w| w == ["--profile", "nv-size"]));
    assert!(native_args.contains(&"profile.nv-size.inherits=\"release\"".to_owned()));
    assert!(native_args.contains(&"profile.nv-size.opt-level=\"z\"".to_owned()));
    assert!(native_args.contains(&"profile.nv-size.lto=\"fat\"".to_owned()));
    assert!(native_args.contains(&"profile.nv-size.codegen-units=1".to_owned()));
    assert!(native_args.contains(&"profile.nv-size.panic=\"abort\"".to_owned()));
    assert!(native_args.contains(&"profile.nv-size.strip=\"symbols\"".to_owned()));
    assert!(native_args.contains(&"--no-default-features".to_owned()));
    assert!(!native_args.contains(&"--release".to_owned()));

    let wasm_size = base(BuildProfile::NvSize, Some("wasm32-unknown-unknown"));
    let wasm_args = wasm_size.cargo_args();
    assert!(wasm_args.contains(&"profile.nv-size.strip=\"debuginfo\"".to_owned()));
    assert!(!wasm_args.contains(&"profile.nv-size.strip=\"symbols\"".to_owned()));
}

#[test]
fn runtime_specs_wire_gating_and_isolated_cmake_cache_keys() {
    let sdk = Path::new("/opt/nv");
    let td = Path::new("/opt/nv/target");
    let mods = vec!["camera".to_owned()];

    let desk_wire = prebuild_runtime_spec(sdk, td, BuildProfile::Release, true, false);
    let desk_nowire = prebuild_runtime_spec(sdk, td, BuildProfile::NvSize, false, false);
    assert!(!desk_wire.no_default_features);
    assert!(desk_nowire.no_default_features);
    assert!(desk_nowire.cargo_args().contains(&"--no-default-features".to_owned()));
    assert!(desk_nowire.cargo_args().contains(&"nv-size".to_owned()));

    let ios_nowire = ios_runtime_staticlib_spec(
        sdk, td, IOS_SIM_RUST_TARGET, BuildProfile::NvSize, false, None, "17.0",
    );
    assert!(ios_nowire.no_default_features);
    assert_eq!(ios_nowire.output_dir_profile_name(), "nv-size");

    let and_nowire = android_runtime_spec_for_target(
        sdk, td, "aarch64-linux-android", BuildProfile::Release, false, BTreeMap::new(),
    );
    assert!(and_nowire.no_default_features);

    assert_eq!(host_variant_suffix(true, false, None), "");
    assert_eq!(host_variant_suffix(false, false, None), "-nowire");
    assert_eq!(host_variant_suffix(true, true, None), "-size");
    assert_eq!(host_variant_suffix(false, true, None), "-nowire-size");
    assert_eq!(host_variant_suffix(true, false, Some("demo-12345678")), "-static-demo-12345678");
    assert_eq!(host_variant_suffix(false, false, Some("demo-12345678")), "-nowire-static-demo-12345678");
    assert_eq!(host_variant_suffix(true, true, Some("demo-12345678")), "-size-static-demo-12345678");
    assert_eq!(host_variant_suffix(false, true, Some("demo-12345678")), "-nowire-size-static-demo-12345678");

    assert_eq!(
        host_cache_dir(td, HostShell::Macos, BuildProfile::Release, false, None, &mods),
        PathBuf::from("/opt/nv/target/nv-hosts/macos-release-nowire-camera")
    );
    assert_eq!(
        host_cache_dir(td, HostShell::Macos, BuildProfile::NvSize, false, None, &mods),
        PathBuf::from("/opt/nv/target/nv-hosts/macos-release-nowire-size-camera")
    );
    assert_eq!(
        host_cache_dir(td, HostShell::Macos, BuildProfile::NvSize, false, Some("demo-12345678"), &mods),
        PathBuf::from("/opt/nv/target/nv-hosts/macos-release-nowire-size-static-demo-12345678-camera")
    );
    assert_eq!(
        ios_sim_host_cache_dir(td, BuildProfile::NvSize, false, None, "17.0", &mods),
        PathBuf::from("/opt/nv/target/nv-hosts/ios-sim-shell-release-nowire-size-ios17.0-camera")
    );
    assert_eq!(
        ios_static_host_cache_dir(td, "iphoneos", BuildProfile::NvSize, false, None, "17.0", &mods),
        PathBuf::from("/opt/nv/target/nv-hosts/ios-host-iphoneos-release-nowire-size-ios17.0-camera")
    );
    assert_eq!(
        android_shell_cache_dir(td, 26, BuildProfile::NvSize, false, None, &mods),
        PathBuf::from("/opt/nv/target/nv-hosts/android-shell-arm64-v8a-api26-release-nowire-size-camera")
    );
}

#[test]
fn minsizerel_dead_strip_cmake_args_and_xcode_size_settings() {
    assert_eq!(cmake_build_type(BuildProfile::Debug), "Debug");
    assert_eq!(cmake_build_type(BuildProfile::Release), "Release");
    assert_eq!(cmake_build_type(BuildProfile::NvSize), "MinSizeRel");

    let mac_args = cmake_configure_args(
        Path::new("/sdk/hosts/macos-shell"),
        Path::new("/t/nv-hosts/macos-release-nowire-size-base"),
        HostShell::Macos,
        BuildProfile::NvSize,
        &[],
        Path::new("/t/nv-size/libnv_runtime.a"),
        false,
        None,
        true,
        true,
    );
    assert!(mac_args.contains(&"-DCMAKE_BUILD_TYPE=MinSizeRel".to_owned()));
    assert!(mac_args.contains(&"-DCMAKE_EXE_LINKER_FLAGS_MINSIZEREL=-Wl,-dead_strip".to_owned()));
    assert!(mac_args.contains(&"-DCMAKE_SHARED_LINKER_FLAGS_MINSIZEREL=-Wl,-dead_strip".to_owned()));

    let linux_args = cmake_configure_args(
        Path::new("/sdk/hosts/gtk-shell"),
        Path::new("/t/nv-hosts/gtk-release-nowire-size-base"),
        HostShell::Gtk,
        BuildProfile::NvSize,
        &[],
        Path::new("/t/nv-size/libnv_runtime.a"),
        false,
        None,
        true,
        false,
    );
    assert!(linux_args.contains(&"-DCMAKE_BUILD_TYPE=MinSizeRel".to_owned()));
    assert!(linux_args.iter().any(|a| a.contains("-ffunction-sections -fdata-sections")));
    assert!(linux_args.contains(&"-DCMAKE_EXE_LINKER_FLAGS_MINSIZEREL=-Wl,--gc-sections".to_owned()));

    let win_args = cmake_configure_args(
        Path::new("/sdk/hosts/windows-shell"),
        Path::new("/t/nv-hosts/windows-release-nowire-size-base"),
        HostShell::Windows,
        BuildProfile::NvSize,
        &[],
        Path::new("/t/nv-size/nv_runtime.lib"),
        false,
        None,
        false,
        false,
    );
    assert!(win_args.contains(&"-DCMAKE_BUILD_TYPE=MinSizeRel".to_owned()));
    assert!(win_args.iter().any(|a| a.contains("/Gy")));
    assert!(win_args.contains(&"-DCMAKE_EXE_LINKER_FLAGS_MINSIZEREL=/OPT:REF /OPT:ICF".to_owned()));

    let ios_sim_args = ios_sim_cmake_configure_args(
        Path::new("/sdk/hosts/ios-shell"),
        Path::new("/t/b"),
        BuildProfile::NvSize,
        &[],
        Path::new("/t/nv-size/libnv_runtime.a"),
        false,
        "17.0",
        true,
    );
    assert!(ios_sim_args.contains(&"-DCMAKE_BUILD_TYPE=MinSizeRel".to_owned()));
    assert!(ios_sim_args.contains(&"-DCMAKE_EXE_LINKER_FLAGS_MINSIZEREL=-Wl,-dead_strip".to_owned()));

    let ios_dev_args = ios_static_host_cmake_configure_args(
        Path::new("/sdk/hosts/ios-shell"),
        Path::new("/t/b"),
        "iphoneos",
        BuildProfile::NvSize,
        &[],
        Path::new("/t/nv-size/libnv_runtime.a"),
        false,
        "17.0",
        true,
    );
    assert!(ios_dev_args.contains(&"-DCMAKE_BUILD_TYPE=MinSizeRel".to_owned()));
    assert!(ios_dev_args.contains(&"-DCMAKE_EXE_LINKER_FLAGS_MINSIZEREL=-Wl,-dead_strip".to_owned()));

    let and_args = android_cmake_configure_args(
        &Path::new("/sdk").join(ANDROID_JNI_CMAKE_DIR),
        Path::new("/t/b"),
        Path::new("/ndk/android.toolchain.cmake"),
        26,
        BuildProfile::NvSize,
        &["linking".to_owned()],
        Path::new("/t/nv-size/libnv_runtime.a"),
        false,
        Path::new("/t/nv-size/libnativeview_image.so"),
        &NinjaLocation::OnPath,
    );
    assert!(and_args.contains(&"-DCMAKE_BUILD_TYPE=MinSizeRel".to_owned()));
    assert!(and_args.contains(&"-DNV_MODULES=linking".to_owned()));
    assert!(and_args.iter().any(|a| a.contains("-ffunction-sections -fdata-sections")));
    assert!(and_args.contains(&"-DCMAKE_SHARED_LINKER_FLAGS_MINSIZEREL=-Wl,--gc-sections".to_owned()));

    let bld = cmake_build_args(Path::new("/t/b"), "nv_windows_shell", BuildProfile::NvSize, true);
    assert!(bld.windows(2).any(|w| w == ["--config", "MinSizeRel"]));
    let tmp = tempdir().expect("tempdir");
    fs::create_dir_all(tmp.path().join("MinSizeRel")).unwrap();
    let exe = tmp.path().join("MinSizeRel/nv_windows_shell.exe");
    fs::write(&exe, b"mz").unwrap();
    assert_eq!(
        locate_cmake_shell_binary(tmp.path(), "nv_windows_shell", BuildProfile::NvSize, ".exe"),
        Some(exe)
    );

    let app_section = AppSection::default();
    let spec = IosXcodeProjectSpec {
        out_dir: Path::new("/tmp/unused"),
        executable: "SizeApp",
        display_name: "Size App",
        bundle_id: "io.github.nativeview.size",
        version: "0.1.0",
        build_number: None,
        min_ios: "17.0",
        team_id: None,
        info_plist_xml: "",
        entitlements_xml: None,
        pair_only: true,
        static_app: false,
        frameworks: &["UIKit".to_owned()],
        link_flags: &[],
        extra_framework_bundles: &[],
        privacy_manifest_xml: None,
        app_manifest_path: Path::new("/repo/Cargo.toml"),
        app_package_name: "size-app",
        app_lib_name: "size_app",
        cargo_target_dir: Path::new("/repo/target"),
        framework_bundle_id: "io.github.nativeview.size.nvapp",
        app: &app_section,
        app_clip: None,
        size_opt: true,
    };
    let (pbx, _, _) = render_pbxproj(&spec);
    assert!(pbx.contains("DEAD_CODE_STRIPPING = YES;"));
    assert!(pbx.contains("GCC_OPTIMIZATION_LEVEL = s;"));
    assert!(pbx.contains("STRIP_INSTALLED_PRODUCT = YES;"));
}

#[test]
fn feature_selection_forwards_to_all_app_cdylib_specs() {
    let app = sample_app();
    let feats = vec!["minimal".to_owned(), "extra".to_owned()];
    let sel = AppFeatureSelection { no_default_features: true, features: &feats };

    for spec in [
        app_cdylib_spec(&app, BuildProfile::NvSize, sel, ".dylib"),
        ios_sim_app_cdylib_spec(&app, BuildProfile::NvSize, sel, None, "17.0"),
        ios_device_app_cdylib_spec(&app, BuildProfile::NvSize, sel, None, "17.0"),
        android_app_cdylib_spec(&app, BuildProfile::NvSize, sel, BTreeMap::new()),
    ] {
        let args = spec.cargo_args();
        assert!(args.contains(&"--no-default-features".to_owned()), "args: {args:?}");
        assert!(args.windows(2).any(|w| w == ["--features", "minimal,extra"]), "args: {args:?}");
        assert!(args.windows(2).any(|w| w == ["--profile", "nv-size"]), "args: {args:?}");
    }
}

#[test]
fn explicit_metadata_features_prune_host_modules_and_render_dry_run_plan() {
    let dir = tempdir().expect("tempdir");
    let sdk = cargo_env::find_workspace_root();

    let mod_a = dir.path().join("mod-cam");
    fs::create_dir_all(mod_a.join("src")).unwrap();
    fs::write(mod_a.join("src/lib.rs"), "").unwrap();
    fs::write(
        mod_a.join("Cargo.toml"),
        "[package]\nname = \"mod-cam\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.nativeview]\nhost_module = \"camera\"\n",
    )
    .unwrap();

    let mod_b = dir.path().join("mod-blur");
    fs::create_dir_all(mod_b.join("src")).unwrap();
    fs::write(mod_b.join("src/lib.rs"), "").unwrap();
    fs::write(
        mod_b.join("Cargo.toml"),
        "[package]\nname = \"mod-blur\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.nativeview]\nhost_module = \"blur\"\n",
    )
    .unwrap();

    let app_dir = dir.path().join("feature-app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(app_dir.join("src/lib.rs"), "").unwrap();
    fs::write(
        app_dir.join("Cargo.toml"),
        "[package]\nname = \"feature-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[features]\ndefault = [\"dep:mod-cam\"]\nblur_only = [\"dep:mod-blur\"]\n\n[dependencies]\nmod-cam = { path = \"../mod-cam\", optional = true }\nmod-blur = { path = \"../mod-blur\", optional = true }\n",
    )
    .unwrap();
    fs::write(
        app_dir.join("nativeview.toml"),
        "[build]\nwire = \"auto\"\nlink = \"dynamic\"\nsize_profile = \"min-size\"\n",
    )
    .unwrap();

    let (def_app, _) = resolve_app_and_optional_sdk_with_features(
        &AppSelector { app_path: Some(app_dir.clone()), package: None },
        Some(&sdk),
        dir.path(),
        None,
        AppMetadataFeatures::Default,
    )
    .expect("default metadata");
    assert_eq!(def_app.host_modules, vec!["camera"]);

    let (bare_app, _) = resolve_app_and_optional_sdk_with_features(
        &AppSelector { app_path: Some(app_dir.clone()), package: None },
        Some(&sdk),
        dir.path(),
        None,
        AppMetadataFeatures::Explicit { no_default_features: true, features: Vec::new() },
    )
    .expect("no-default metadata");
    assert!(bare_app.host_modules.is_empty(), "got: {:?}", bare_app.host_modules);

    let (blur_app, _) = resolve_app_and_optional_sdk_with_features(
        &AppSelector { app_path: Some(app_dir.clone()), package: None },
        Some(&sdk),
        dir.path(),
        None,
        AppMetadataFeatures::Explicit {
            no_default_features: true,
            features: vec!["blur_only".into()],
        },
    )
    .expect("blur_only metadata");
    assert_eq!(blur_app.host_modules, vec!["blur"]);

    let plan = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir.clone()),
            target: Some("macos".into()),
            shell: Some("macos".into()),
            sdk_root: Some(sdk.clone()),
            release: true,
            dry_run: true,
            profile_args: BuildProfileCliArgs {
                features: vec!["blur_only".into()],
                no_default_features: true,
                wire: None,
                link: None,
                size_opt: false,
                internal_only: false,
            },
            ..Default::default()
        },
        dir.path(),
    )
    .expect("macos release dry-run");
    assert!(plan.contains("profile:  nv-size"), "plan:\n{plan}");
    assert!(plan.contains("wire:     off"), "plan:\n{plan}");
    assert!(plan.contains("modules:  blur"), "plan:\n{plan}");
    assert!(!plan.contains("camera"), "camera should be pruned:\n{plan}");
    assert!(plan.contains("--no-default-features --features blur_only"), "plan:\n{plan}");
    assert!(plan.contains("-p nativeview-runtime --lib --crate-type staticlib --no-default-features"), "plan:\n{plan}");
    assert!(plan.contains("macos-release-nowire-size-blur"), "plan:\n{plan}");
    assert!(plan.contains("-DCMAKE_BUILD_TYPE=MinSizeRel"), "plan:\n{plan}");
    assert!(plan.contains("-DNV_MODULES=blur"), "plan:\n{plan}");
    assert!(plan.contains("-Wl,-dead_strip"), "plan:\n{plan}");

    let pair_plan = run_run_command(
        AppRunOptions {
            app_path: Some(app_dir),
            target: Some("ios-sim".into()),
            sdk_root: Some(sdk),
            release: true,
            pair_only: true,
            dry_run: true,
            ..Default::default()
        },
        dir.path(),
    )
    .expect("ios-sim pair-only release dry-run");
    assert!(pair_plan.contains("wire:     on"), "pair-only must keep wire on:\n{pair_plan}");
    assert!(pair_plan.contains("ios-sim-shell-release-size-ios17.0-camera"), "plan:\n{pair_plan}");
    assert!(!pair_plan.contains("-nowire"), "pair-only should not use -nowire cache:\n{pair_plan}");
}

#[test]
fn android_jni_cmakelists_supports_optional_nv_modules_pruning_with_full_default() {
    let sdk = cargo_env::find_workspace_root();
    let cmake = fs::read_to_string(sdk.join(ANDROID_JNI_CMAKE_DIR).join("CMakeLists.txt"))
        .expect("read host-java/jni/CMakeLists.txt");
    assert!(cmake.contains("set(NV_MODULES \"\" CACHE STRING"), "missing NV_MODULES cache var");
    assert!(cmake.contains("_nv_android_prune_modules"), "missing pruning branch");
    assert!(cmake.contains("NV_ANDROID_DIRECT_JNI_SOURCES"), "missing generated JNI list");
}

#[test]
fn apple_release_builds_enable_dead_strip_and_xcode_stripping_without_size_opt() {
    let p = Path::new;
    let mac_rel = cmake_configure_args(
        p("/sdk/hosts/macos-shell"), p("/t/b"), HostShell::Macos, BuildProfile::Release,
        &[], p("/t/release/libnv_runtime.a"), false, None, true, true,
    );
    assert!(mac_rel.contains(&"-DCMAKE_BUILD_TYPE=Release".to_owned()));
    assert!(mac_rel.contains(&"-DCMAKE_EXE_LINKER_FLAGS_RELEASE=-Wl,-dead_strip".to_owned()));
    assert!(mac_rel.contains(&"-DCMAKE_SHARED_LINKER_FLAGS_RELEASE=-Wl,-dead_strip".to_owned()));
    assert!(mac_rel.contains(&"-DNV_ALLOW_PRIVATE_APIS=OFF".to_owned()));
    assert!(mac_rel.contains(&"-DCMAKE_C_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned()));
    assert!(mac_rel.contains(&"-DCMAKE_CXX_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned()));
    assert!(mac_rel.contains(&"-DCMAKE_OBJC_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned()));
    assert!(mac_rel.contains(&"-DCMAKE_OBJCXX_FLAGS=-DNV_ALLOW_PRIVATE_APIS=0".to_owned()));

    let mac_dbg = cmake_configure_args(
        p("/sdk/hosts/macos-shell"), p("/t/b"), HostShell::Macos, BuildProfile::Debug,
        &[], p("/t/debug/libnv_runtime.a"), false, None, true, true,
    );
    assert!(!mac_dbg.iter().any(|a| a.contains("-Wl,-dead_strip")));
    assert!(!mac_dbg.iter().any(|a| a.contains("NV_ALLOW_PRIVATE_APIS")));

    let sim_rel = ios_sim_cmake_configure_args(
        p("/sdk/hosts/ios-shell"), p("/t/b"), BuildProfile::Release,
        &[], p("/t/release/libnv_runtime.a"), false, "17.0", true,
    );
    assert!(sim_rel.contains(&"-DCMAKE_EXE_LINKER_FLAGS_RELEASE=-Wl,-dead_strip".to_owned()));

    let dev_rel = ios_static_host_cmake_configure_args(
        p("/sdk/hosts/ios-shell"), p("/t/b"), "iphoneos", BuildProfile::Release,
        &[], p("/t/release/libnv_runtime.a"), false, "17.0", true,
    );
    assert!(dev_rel.contains(&"-DCMAKE_EXE_LINKER_FLAGS_RELEASE=-Wl,-dead_strip".to_owned()));

    let app_section = AppSection::default();
    let (pbx, _, _) = render_pbxproj(&IosXcodeProjectSpec {
        out_dir: p("/tmp/unused"), executable: "RelApp", display_name: "Rel App",
        bundle_id: "io.github.nativeview.rel", version: "0.1.0", build_number: None,
        min_ios: "17.0", team_id: None, info_plist_xml: "", entitlements_xml: None,
        pair_only: false, static_app: true, frameworks: &["UIKit".to_owned()], link_flags: &[],
        extra_framework_bundles: &[], privacy_manifest_xml: None,
        app_manifest_path: p("/repo/Cargo.toml"), app_package_name: "rel-app",
        app_lib_name: "rel_app", cargo_target_dir: p("/repo/target"),
        framework_bundle_id: "io.github.nativeview.rel.nvapp", app: &app_section,
        app_clip: None, size_opt: false,
    });
    assert!(pbx.contains("DEAD_CODE_STRIPPING = YES;"));
    assert!(pbx.contains("DEPLOYMENT_POSTPROCESSING = YES;"));
    assert!(pbx.contains("STRIP_INSTALLED_PRODUCT = YES;"));
    assert!(pbx.contains("STRIP_STYLE = \"non-global\";"));
    assert!(pbx.contains("\"-Wl,-u,_nv_get_interface\""));
}
