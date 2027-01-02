//! Unit tests for Phase 2 unified static release linking:
//! `LinkMode` CLI/manifest resolution, `crate-type` `"rlib"` detection / fallback / explicit error,
//! synthetic `staticlib` leaf generation, CMake `-static` cache isolation, and `--dry-run` plans.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use nativeview_test_support::slashes;
use nativeview_cli::manifest::{AppSection, LinkMode, NvManifest};
use tempfile::tempdir;

use super::android::bundle::{
    android_cmake_configure_args, android_shell_cache_dir, ANDROID_JNI_CMAKE_DIR,
};
use super::android::tools::NinjaLocation;
use super::apple::ios_bundle::{ios_sim_cmake_configure_args, ios_sim_host_cache_dir};
use super::apple::ios_device::{ios_static_host_cache_dir, ios_static_host_cmake_configure_args};
use super::apple::xcode_proj::emit_ios_xcode_project;
use super::apple::xcode_script::IosXcodeProjectSpec;
use super::host_cache::{cmake_configure_args, host_cache_dir, HostShell};
use super::options::{
    desktop_shell_launch_args, resolve_link_policy, target_shell_supports_static_link,
    AppFeatureSelection, BuildProfileCliArgs,
};
use super::pipeline::{run_build_command, AppBuildOptions, BuildTarget};
use super::static_leaf::{
    materialize_static_leaf, render_static_leaf_cargo_toml, render_static_leaf_lib_rs,
    static_leaf_artifact_spec, static_leaf_expected_archive_path, static_leaf_layout,
    StaticLeafSpec,
};
use crate::cargo_env::BuildProfile;

#[test]
fn link_mode_cli_parsing_and_policy_resolution() {
    assert_eq!(LinkMode::parse_cli("auto").unwrap(), LinkMode::Auto);
    assert_eq!(LinkMode::parse_cli("STATIC").unwrap(), LinkMode::Static);
    assert_eq!(LinkMode::parse_cli("Dynamic").unwrap(), LinkMode::Dynamic);
    assert!(LinkMode::parse_cli("hybrid").is_err());

    assert!(target_shell_supports_static_link(BuildTarget::Macos, Some(HostShell::Macos)));
    assert!(!target_shell_supports_static_link(BuildTarget::Macos, Some(HostShell::Skia)));
    assert!(!target_shell_supports_static_link(BuildTarget::Macos, Some(HostShell::Tui)));
    assert!(target_shell_supports_static_link(BuildTarget::Linux, Some(HostShell::Gtk)));
    assert!(target_shell_supports_static_link(BuildTarget::Linux, Some(HostShell::Qt)));
    assert!(!target_shell_supports_static_link(BuildTarget::Linux, Some(HostShell::Skia)));
    assert!(target_shell_supports_static_link(BuildTarget::Windows, Some(HostShell::Windows)));
    assert!(target_shell_supports_static_link(BuildTarget::IosSim, None));
    assert!(target_shell_supports_static_link(BuildTarget::Ios, None));
    assert!(target_shell_supports_static_link(BuildTarget::Android, Some(HostShell::View)));
    assert!(!target_shell_supports_static_link(BuildTarget::Web, None));
    assert!(!target_shell_supports_static_link(BuildTarget::WasmGuest, None));

    let manifest = Path::new("/tmp/demo/Cargo.toml");

    // Auto + release + rlib + runtime sources => static, no warning.
    let auto_ok = resolve_link_policy(
        None,
        LinkMode::Auto,
        BuildTarget::Macos,
        Some(HostShell::Macos),
        true,
        false,
        true,
        true,
        "demo",
        manifest,
    )
    .unwrap();
    assert!(auto_ok.static_link);
    assert!(auto_ok.warning.is_none());

    // Auto + debug => dynamic, no warning.
    let auto_debug = resolve_link_policy(
        None,
        LinkMode::Auto,
        BuildTarget::Macos,
        Some(HostShell::Macos),
        false,
        false,
        true,
        true,
        "demo",
        manifest,
    )
    .unwrap();
    assert!(!auto_debug.static_link);
    assert!(auto_debug.warning.is_none());

    // Auto + pair-only => dynamic, no warning.
    let auto_pair = resolve_link_policy(
        None,
        LinkMode::Auto,
        BuildTarget::IosSim,
        None,
        true,
        true,
        true,
        true,
        "demo",
        manifest,
    )
    .unwrap();
    assert!(!auto_pair.static_link);
    assert!(auto_pair.warning.is_none());

    // Auto + release + missing rlib => dynamic fallback with actionable warning.
    let auto_fallback = resolve_link_policy(
        None,
        LinkMode::Auto,
        BuildTarget::Macos,
        Some(HostShell::Macos),
        true,
        false,
        true,
        false,
        "demo",
        manifest,
    )
    .unwrap();
    assert!(!auto_fallback.static_link);
    let warn = auto_fallback.warning.expect("missing rlib must emit warning");
    assert!(warn.contains("crate-type = [\"cdylib\", \"rlib\"]"), "warn: {warn}");

    // Explicit --link static + missing rlib => hard error.
    let err_no_rlib = resolve_link_policy(
        Some("static"),
        LinkMode::Auto,
        BuildTarget::Macos,
        Some(HostShell::Macos),
        true,
        false,
        true,
        false,
        "demo",
        manifest,
    )
    .unwrap_err();
    assert!(err_no_rlib.contains("rlib"), "err: {err_no_rlib}");

    // Explicit --link static + packaged SDK (no runtime sources) => hard error.
    let err_no_src = resolve_link_policy(
        Some("static"),
        LinkMode::Auto,
        BuildTarget::Macos,
        Some(HostShell::Macos),
        true,
        false,
        false,
        true,
        "demo",
        manifest,
    )
    .unwrap_err();
    assert!(err_no_src.contains("packages/core/runtime/Cargo.toml"), "err: {err_no_src}");

    // Explicit --link static + unsupported shell => hard error.
    let err_skia = resolve_link_policy(
        Some("static"),
        LinkMode::Auto,
        BuildTarget::Macos,
        Some(HostShell::Skia),
        true,
        false,
        true,
        true,
        "demo",
        manifest,
    )
    .unwrap_err();
    assert!(err_skia.contains("not supported"), "err: {err_skia}");

    // Explicit --link dynamic overrides manifest static.
    let cli_dyn = resolve_link_policy(
        Some("dynamic"),
        LinkMode::Static,
        BuildTarget::Macos,
        Some(HostShell::Macos),
        true,
        false,
        true,
        true,
        "demo",
        manifest,
    )
    .unwrap();
    assert!(!cli_dyn.static_link);
    assert_eq!(cli_dyn.mode, LinkMode::Dynamic);
}

#[test]
fn static_leaf_generation_hashing_and_materialization() {
    let dir = tempdir().expect("tempdir");
    let sdk = dir.path().join("sdk");
    let target = dir.path().join("target");
    let app_dir = dir.path().join("my-app");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(dir.path().join("Cargo.lock"), "# lock\n").unwrap();

    let feats = vec!["blur".to_owned(), "camera".to_owned()];
    let spec_nowire = StaticLeafSpec {
        sdk_root: &sdk,
        target_dir: &target,
        workspace_root: dir.path(),
        app_package_name: "my-demo-app",
        app_manifest_dir: &app_dir,
        wire_enabled: false,
        features: AppFeatureSelection { no_default_features: true, features: &feats },
        profile: BuildProfile::NvSize,
        custom_profile: None,
        target_triple: Some("aarch64-apple-ios-sim"),
        env: BTreeMap::new(),
        is_windows_msvc: false,
    };
    let spec_wire = StaticLeafSpec { wire_enabled: true, ..spec_nowire.clone() };

    let layout_a = static_leaf_layout(&spec_nowire);
    let layout_b = static_leaf_layout(&spec_wire);
    assert_ne!(layout_a.crate_dir, layout_b.crate_dir);
    assert_ne!(layout_a.package_name, layout_b.package_name);
    assert!(layout_a.crate_dir.starts_with(target.join("nv-static-app")));

    let toml_a = render_static_leaf_cargo_toml(&spec_nowire, &layout_a);
    assert!(toml_a.contains("[workspace]"));
    assert!(toml_a.contains("crate-type = [\"staticlib\"]"));
    assert!(toml_a.contains("package = \"nativeview-runtime\""));
    assert!(toml_a.contains("default-features = false"));
    assert!(toml_a.contains("package = \"my-demo-app\""));
    assert!(toml_a.contains("features = [\"blur\", \"camera\"]"));
    assert!(toml_a.contains("[profile.release]"));
    assert!(toml_a.contains("lto = \"thin\""));

    let lib_rs = render_static_leaf_lib_rs();
    assert!(lib_rs.contains("extern crate nv_user_app as _;"));
    assert!(lib_rs.contains("nv_runtime_get_interface"));
    assert!(lib_rs.contains("nv_get_interface"));
    assert!(lib_rs.contains("#[used]"));

    let materialized = materialize_static_leaf(&spec_nowire).expect("materialize");
    assert!(materialized.manifest_path.is_file());
    assert!(materialized.lib_rs_path.is_file());
    assert!(materialized.crate_dir.join("Cargo.lock").is_file());

    let art = static_leaf_artifact_spec(&spec_nowire, &materialized);
    assert_eq!(art.profile, BuildProfile::NvSize);
    assert_eq!(art.crate_type_override, Some("staticlib"));
    assert_eq!(art.target_triple.as_deref(), Some("aarch64-apple-ios-sim"));

    let expected_archive = static_leaf_expected_archive_path(&spec_nowire, &materialized);
    assert!(slashes(expected_archive.to_string_lossy())
        .contains("aarch64-apple-ios-sim/nv-size/libnv_static_"));
    assert!(toml_a.contains("[profile.nv-size]"));
}

#[test]
fn static_leaf_propagates_custom_profile_from_workspace_manifest() {
    let dir = tempfile::tempdir().expect("tempdir");
    let sdk = dir.path().join("sdk");
    let app_dir = dir.path().join("site");
    let target = dir.path().join("target");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"site\"]\n\n[profile.clip]\ninherits = \"release\"\nopt-level = \"z\"\nlto = true\ncodegen-units = 1\npanic = \"abort\"\nstrip = \"symbols\"\n",
    )
    .unwrap();

    let feats = vec!["native-clip".to_owned()];
    let spec = StaticLeafSpec {
        sdk_root: &sdk,
        target_dir: &target,
        workspace_root: dir.path(),
        app_package_name: "portfolio",
        app_manifest_dir: &app_dir,
        wire_enabled: false,
        features: AppFeatureSelection { no_default_features: true, features: &feats },
        profile: BuildProfile::Release,
        custom_profile: Some("clip"),
        target_triple: Some("aarch64-apple-ios"),
        env: BTreeMap::new(),
        is_windows_msvc: false,
    };
    let layout = static_leaf_layout(&spec);
    let rendered = render_static_leaf_cargo_toml(&spec, &layout);
    assert!(rendered.contains("[profile.clip]"), "{rendered}");
    assert!(rendered.contains("opt-level = \"z\""), "{rendered}");
    assert!(rendered.contains("panic = \"abort\""), "{rendered}");
    assert!(rendered.contains("strip = \"symbols\""), "{rendered}");
    // Must parse as valid TOML.
    let parsed: toml::Value = toml::from_str(&rendered).expect("valid synthetic Cargo.toml");
    assert_eq!(parsed["profile"]["clip"]["opt-level"].as_str(), Some("z"));
}

#[test]
fn static_cmake_cache_keys_and_flags_are_isolated_from_dynamic() {
    let td = Path::new("/opt/nv/target");
    let mods = vec!["camera".to_owned()];

    let dyn_mac = host_cache_dir(td, HostShell::Macos, BuildProfile::Release, false, None, &mods);
    let sta_mac =
        host_cache_dir(td, HostShell::Macos, BuildProfile::Release, false, Some("demo-11111111"), &mods);
    let sta_mac_b =
        host_cache_dir(td, HostShell::Macos, BuildProfile::Release, false, Some("other-22222222"), &mods);
    assert_ne!(dyn_mac, sta_mac);
    assert_ne!(sta_mac, sta_mac_b);
    assert!(sta_mac.to_string_lossy().ends_with("macos-release-nowire-static-demo-11111111-camera"));

    let sta_sim =
        ios_sim_host_cache_dir(td, BuildProfile::Release, false, Some("demo-11111111"), "17.0", &mods);
    let sta_sim_b =
        ios_sim_host_cache_dir(td, BuildProfile::Release, false, Some("other-22222222"), "17.0", &mods);
    assert_ne!(sta_sim, sta_sim_b);
    assert!(sta_sim
        .to_string_lossy()
        .ends_with("ios-sim-shell-release-nowire-static-demo-11111111-ios17.0-camera"));

    let sta_ios = ios_static_host_cache_dir(
        td,
        "iphoneos",
        BuildProfile::NvSize,
        false,
        Some("demo-11111111"),
        "17.0",
        &mods,
    );
    let sta_ios_b = ios_static_host_cache_dir(
        td,
        "iphoneos",
        BuildProfile::NvSize,
        false,
        Some("other-22222222"),
        "17.0",
        &mods,
    );
    assert_ne!(sta_ios, sta_ios_b);
    assert!(sta_ios
        .to_string_lossy()
        .ends_with("ios-host-iphoneos-release-nowire-size-static-demo-11111111-ios17.0-camera"));

    let sta_and =
        android_shell_cache_dir(td, 26, BuildProfile::Release, false, Some("demo-11111111"), &mods);
    let sta_and_b =
        android_shell_cache_dir(td, 26, BuildProfile::Release, false, Some("other-22222222"), &mods);
    assert_ne!(sta_and, sta_and_b);
    assert!(sta_and
        .to_string_lossy()
        .ends_with("android-shell-arm64-v8a-api26-release-nowire-static-demo-11111111-camera"));

    let mac_cfg = cmake_configure_args(
        Path::new("/sdk/hosts/macos-shell"),
        &sta_mac,
        HostShell::Macos,
        BuildProfile::Release,
        &mods,
        Path::new("/t/release/libnv_static_app.a"),
        true,
        None,
        true,
        true,
    );
    assert!(mac_cfg.contains(&"-DNV_STATIC_APP=1".to_owned()));

    let sim_cfg = ios_sim_cmake_configure_args(
        Path::new("/sdk/hosts/ios-shell"),
        &sta_sim,
        BuildProfile::Release,
        &mods,
        Path::new("/t/release/libnv_static_app.a"),
        true,
        "17.0",
        true,
    );
    assert!(sim_cfg.contains(&"-DNV_STATIC_APP=1".to_owned()));

    let ios_cfg = ios_static_host_cmake_configure_args(
        Path::new("/sdk/hosts/ios-shell"),
        &sta_ios,
        "iphoneos",
        BuildProfile::NvSize,
        &mods,
        Path::new("/t/nv-size/libnv_static_app.a"),
        true,
        "17.0",
        true,
    );
    assert!(ios_cfg.contains(&"-DNV_STATIC_APP=1".to_owned()));

    let and_cfg = android_cmake_configure_args(
        &Path::new("/sdk").join(ANDROID_JNI_CMAKE_DIR),
        &sta_and,
        Path::new("/ndk/android.toolchain.cmake"),
        26,
        BuildProfile::Release,
        &mods,
        Path::new("/t/release/libnv_static_app.a"),
        true,
        Path::new("/t/release/libnativeview_image.so"),
        &NinjaLocation::OnPath,
    );
    assert!(and_cfg.contains(&"-DNV_STATIC_APP=1".to_owned()));

    // Static desktop launch args omit `--dylib`.
    let launch_args = desktop_shell_launch_args(HostShell::Gtk, None, &NvManifest::default(), &[]);
    assert!(!launch_args.iter().any(|a| a == "--dylib"));
}

#[test]
fn static_ios_xcodeproj_omits_nvapp_framework_and_build_script() {
    let dir = tempdir().expect("tempdir");
    let app = AppSection::default();
    let info_plist = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict><key>CFBundleExecutable</key><string>StaticApp</string></dict>\n</plist>\n";
    let out = emit_ios_xcode_project(&IosXcodeProjectSpec {
        out_dir: dir.path(),
        executable: "StaticApp",
        display_name: "Static App",
        bundle_id: "io.github.nativeview.staticapp",
        version: "0.1.0",
        build_number: None,
        min_ios: "17.0",
        team_id: None,
        info_plist_xml: info_plist,
        entitlements_xml: None,
        pair_only: false,
        static_app: true,
        frameworks: &["UIKit".to_owned()],
        link_flags: &[],
        extra_framework_bundles: &[],
        privacy_manifest_xml: None,
        app_manifest_path: &dir.path().join("Cargo.toml"),
        app_package_name: "static-app",
        app_lib_name: "static_app",
        cargo_target_dir: dir.path(),
        framework_bundle_id: "io.github.nativeview.staticapp.nvapp",
        app: &app,
        app_clip: None,
        size_opt: false,
    })
    .expect("emit static xcodeproj");

    assert!(out.build_script_path.is_none(), "static iOS app must omit build-rust-app.sh");
    let pbx = fs::read_to_string(&out.pbxproj_path).unwrap();
    assert!(!pbx.contains("NvApp.framework"), "static iOS xcodeproj must not embed NvApp.framework");
    assert!(pbx.contains("\"-Wl,-u,_nv_get_interface\""), "static iOS xcodeproj must keep nv_get_interface");

    // Both Apple shell CMakeLists support NV_STATIC_APP_LIB, NV_STATIC_APP_LINKED=1,
    // `-Wl,-u,_nv_get_interface`, and Release/MinSizeRel `-Wl,-dead_strip`.
    let root = crate::cargo_env::find_workspace_root();
    for rel in ["hosts/macos-shell/CMakeLists.txt", "hosts/ios-shell/CMakeLists.txt"] {
        let cmake = fs::read_to_string(root.join(rel)).expect(rel);
        assert!(cmake.contains("NV_STATIC_APP_LIB"), "{rel} missing NV_STATIC_APP_LIB");
        assert!(cmake.contains("NV_STATIC_APP_LINKED=1"), "{rel} missing NV_STATIC_APP_LINKED=1");
        assert!(cmake.contains("-Wl,-u,_nv_get_interface"), "{rel} missing -Wl,-u,_nv_get_interface");
        assert!(cmake.contains("-Wl,-dead_strip"), "{rel} missing -Wl,-dead_strip");
    }
}

#[test]
fn release_dry_run_switches_between_static_and_dynamic_based_on_rlib() {
    let dir = tempdir().expect("tempdir");
    let sdk = dir.path().join("sdk");
    fs::create_dir_all(sdk.join("hosts/macos-shell")).unwrap();
    fs::create_dir_all(sdk.join("packages/core/abi")).unwrap();
    fs::create_dir_all(sdk.join("packages/core/runtime")).unwrap();
    fs::write(sdk.join("packages/core/runtime/Cargo.toml"), "[package]\nname = \"nativeview-runtime\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();

    let app_rlib = dir.path().join("app-rlib");
    fs::create_dir_all(app_rlib.join("src")).unwrap();
    fs::write(
        app_rlib.join("Cargo.toml"),
        "[package]\nname = \"static-demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n",
    )
    .unwrap();
    fs::write(app_rlib.join("src/lib.rs"), "").unwrap();

    let plan_static = run_build_command(
        AppBuildOptions {
            app_path: Some(app_rlib.clone()),
            target: Some("macos".into()),
            shell: Some("macos".into()),
            sdk_root: Some(sdk.clone()),
            release: true,
            dry_run: true,
            ..Default::default()
        },
        dir.path(),
    )
    .expect("static macos release dry-run");
    assert!(plan_static.contains("link:     static"), "plan:\n{plan_static}");
    assert!(plan_static.contains("-DNV_STATIC_APP=1"), "plan:\n{plan_static}");
    assert!(plan_static.contains("macos-release-nowire-static-static-demo-"), "plan:\n{plan_static}");
    assert!(!plan_static.contains("libnv_app.dylib"), "plan:\n{plan_static}");

    // Explicit `--link dynamic` forces dynamic even when `rlib` is present.
    let plan_dyn = run_build_command(
        AppBuildOptions {
            app_path: Some(app_rlib),
            target: Some("macos".into()),
            shell: Some("macos".into()),
            sdk_root: Some(sdk.clone()),
            release: true,
            dry_run: true,
            profile_args: BuildProfileCliArgs {
                link: Some("dynamic".into()),
                ..Default::default()
            },
            ..Default::default()
        },
        dir.path(),
    )
    .expect("dynamic override dry-run");
    assert!(plan_dyn.contains("link:     dynamic"), "plan:\n{plan_dyn}");
    assert!(!plan_dyn.contains("-DNV_STATIC_APP=1"), "plan:\n{plan_dyn}");
    assert!(plan_dyn.contains("libnv_app.dylib"), "plan:\n{plan_dyn}");

    // Crate without `"rlib"` falls back to dynamic in auto mode, and errors on `--link static`.
    let app_cdylib_only = dir.path().join("app-cdylib");
    fs::create_dir_all(app_cdylib_only.join("src")).unwrap();
    fs::write(
        app_cdylib_only.join("Cargo.toml"),
        "[package]\nname = \"cdylib-only\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n",
    )
    .unwrap();
    fs::write(app_cdylib_only.join("src/lib.rs"), "").unwrap();

    let plan_fallback = run_build_command(
        AppBuildOptions {
            app_path: Some(app_cdylib_only.clone()),
            target: Some("macos".into()),
            shell: Some("macos".into()),
            sdk_root: Some(sdk.clone()),
            release: true,
            dry_run: true,
            ..Default::default()
        },
        dir.path(),
    )
    .expect("auto fallback dry-run");
    assert!(plan_fallback.contains("link:     dynamic"), "plan:\n{plan_fallback}");

    let err = run_build_command(
        AppBuildOptions {
            app_path: Some(app_cdylib_only),
            target: Some("macos".into()),
            shell: Some("macos".into()),
            sdk_root: Some(sdk),
            release: true,
            dry_run: true,
            profile_args: BuildProfileCliArgs {
                link: Some("static".into()),
                ..Default::default()
            },
            ..Default::default()
        },
        dir.path(),
    )
    .unwrap_err();
    assert!(err.contains("rlib"), "err: {err}");
}

#[test]
fn static_leaf_syncs_cargo_lock_and_forwards_workspace_patches() {
    let dir = tempdir().expect("tempdir");
    let sdk = dir.path().join("sdk");
    let target = dir.path().join("target");
    let app_dir = dir.path().join("my-app");
    fs::create_dir_all(&app_dir).unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"my-app\"]\n\n\
         [patch.crates-io]\n\
         foo = { path = \"vendor/foo\" }\n\
         bar = { git = \"https://example.com/bar.git\", rev = \"deadbeef\" }\n",
    )
    .unwrap();
    let lock_path = dir.path().join("Cargo.lock");
    fs::write(&lock_path, "# lock v1\n").unwrap();

    let spec = StaticLeafSpec {
        sdk_root: &sdk,
        target_dir: &target,
        workspace_root: dir.path(),
        app_package_name: "my-app",
        app_manifest_dir: &app_dir,
        wire_enabled: false,
        features: AppFeatureSelection::default(),
        profile: BuildProfile::Release,
        custom_profile: None,
        target_triple: None,
        env: BTreeMap::new(),
        is_windows_msvc: false,
    };

    let layout = materialize_static_leaf(&spec).expect("first materialize");
    let dst_lock = layout.crate_dir.join("Cargo.lock");
    assert_eq!(fs::read_to_string(&dst_lock).unwrap(), "# lock v1\n");

    let rendered = fs::read_to_string(&layout.manifest_path).unwrap();
    assert!(rendered.contains("[patch.crates-io.foo]"), "rendered:\n{rendered}");
    assert!(
        rendered.contains(&dir.path().join("vendor/foo").display().to_string()),
        "relative patch path must be absolutized:\n{rendered}"
    );
    assert!(rendered.contains("https://example.com/bar.git"), "rendered:\n{rendered}");

    // Re-materializing with unchanged Cargo.lock preserves mtime.
    let mtime_before = fs::metadata(&dst_lock).unwrap().modified().unwrap();
    materialize_static_leaf(&spec).expect("second materialize");
    assert_eq!(fs::metadata(&dst_lock).unwrap().modified().unwrap(), mtime_before);

    // Updating workspace Cargo.lock syncs the new bytes to the synthetic leaf.
    fs::write(&lock_path, "# lock v2\n").unwrap();
    materialize_static_leaf(&spec).expect("third materialize");
    assert_eq!(fs::read_to_string(&dst_lock).unwrap(), "# lock v2\n");
}

#[test]
fn stale_staged_app_shared_libs_are_removed_on_static_rebuild() {
    let dir = tempdir().expect("tempdir");
    let stale_files = [
        dir.path().join("libnv_app.dylib"),
        dir.path().join("libnv_app.so"),
        dir.path().join("nv_app.dll"),
        dir.path().join("libdemo_app.dylib"),
        dir.path().join("libdemo_app.so"),
        dir.path().join("demo_app.dll"),
    ];
    let keep = dir.path().join("nv_gtk_shell");
    for f in &stale_files {
        fs::write(f, b"stale").unwrap();
    }
    fs::write(&keep, b"shell").unwrap();

    super::pipeline::remove_stale_staged_app_libs(dir.path(), "demo_app");
    for f in &stale_files {
        assert!(!f.exists(), "stale shared lib must be removed: {}", f.display());
    }
    assert!(keep.is_file(), "host shell binary must be preserved");
}
