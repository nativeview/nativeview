//! Unit tests for Phase 3 iOS App Clip integration with Phase 1 (`nv-size`, `wire=off`,
//! feature-scoped `-DNV_MODULES` auto-pruning) and Phase 2 (unified static release linking).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AppleAppClipSection, SizeProfileMode, WireMode};
use tempfile::tempdir;

use super::clip::{
    app_clip_has_distinct_rust_config, app_clip_static_leaf_spec, merge_app_clip_features,
};
use super::ios_bundle::IOS_SIM_RUST_TARGET;
use crate::build::options::{
    resolve_build_profile, resolve_wire_enabled, AppFeatureSelection, BuildProfileCliArgs,
};
use crate::build::pipeline::{run_build_command, AppBuildOptions, BuildTarget};
use crate::build::static_leaf::{
    render_static_leaf_cargo_toml, static_leaf_artifact_spec, static_leaf_expected_archive_path,
    static_leaf_layout,
};
use crate::cargo_env::{AppContext, BuildProfile};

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
        has_rlib: true,
        has_web_feature: false,
        has_wasm_guest_feature: false,
        dev_features: Vec::new(),
        has_lockfile: false,
        host_modules: vec!["camera".into(), "linking".into()],
        module_permissions: Vec::new(),
        path_deps: Vec::new(),
    }
}

fn create_fake_sdk(root: &Path) -> PathBuf {
    let sdk = root.join("sdk");
    fs::create_dir_all(sdk.join("hosts/ios-shell")).unwrap();
    fs::create_dir_all(sdk.join("packages/core/abi")).unwrap();
    fs::create_dir_all(sdk.join("packages/core/runtime")).unwrap();
    fs::write(sdk.join("packages/core/runtime/Cargo.toml"), "[package]\nname = \"nativeview-runtime\"\nversion = \"0.1.0\"\n").unwrap();
    sdk
}

fn create_clip_fixture(root: &Path, explicit_modules: Option<&[&str]>) -> (PathBuf, PathBuf) {
    let sdk = create_fake_sdk(root);
    let mod_cam = root.join("mod-cam");
    fs::create_dir_all(mod_cam.join("src")).unwrap();
    fs::write(
        mod_cam.join("Cargo.toml"),
        "[package]\nname = \"fake-cam\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.nativeview]\nhost_module = \"camera\"\n",
    )
    .unwrap();
    fs::write(mod_cam.join("src/lib.rs"), "").unwrap();

    let mod_link = root.join("mod-link");
    fs::create_dir_all(mod_link.join("src")).unwrap();
    fs::write(
        mod_link.join("Cargo.toml"),
        "[package]\nname = \"fake-link\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[package.metadata.nativeview]\nhost_module = \"linking\"\n",
    )
    .unwrap();
    fs::write(mod_link.join("src/lib.rs"), "").unwrap();

    let app_dir = root.join("clip-demo");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("Cargo.toml"),
        format!(
            "[package]\nname = \"clip-demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
             [workspace]\n\n\
             [lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n\n\
             [features]\ndefault = [\"full\"]\nfull = [\"dep:fake-cam\", \"dep:fake-link\"]\nclip = [\"dep:fake-link\"]\n\n\
             [dependencies]\nfake-cam = {{ path = \"{}\", optional = true }}\nfake-link = {{ path = \"{}\", optional = true }}\n",
            // A backslash is an escape in TOML; Windows takes slashes too.
            mod_cam.display().to_string().replace('\\', "/"),
            mod_link.display().to_string().replace('\\', "/"),
        ),
    )
    .unwrap();
    fs::write(app_dir.join("src/lib.rs"), "").unwrap();

    let mods_line = match explicit_modules {
        Some(list) => {
            let quoted: Vec<String> = list.iter().map(|m| format!("\"{m}\"")).collect();
            format!("modules = [{}]\n", quoted.join(", "))
        }
        None => String::new(),
    };
    fs::write(
        app_dir.join("nativeview.toml"),
        format!(
            "[app]\nname = \"ClipDemo\"\nid = \"org.nativeview.clipdemo\"\n\n\
             [apple.app_clip]\nname = \"ClipDemo Mini\"\nno_default_features = true\nfeatures = [\"clip\"]\n{mods_line}"
        ),
    )
    .unwrap();
    (app_dir, sdk)
}

#[test]
fn app_clip_size_profile_and_wire_resolution() {
    // Release App Clip defaults to NvSize under SizeProfileMode::Auto.
    assert_eq!(
        resolve_build_profile(true, false, SizeProfileMode::Auto, BuildTarget::IosSim, true),
        BuildProfile::NvSize
    );
    assert_eq!(
        resolve_build_profile(true, false, SizeProfileMode::Auto, BuildTarget::Ios, true),
        BuildProfile::NvSize
    );
    // Explicit [build].size_profile = "release" overrides Auto unless --size-opt is passed.
    assert_eq!(
        resolve_build_profile(true, false, SizeProfileMode::Release, BuildTarget::IosSim, true),
        BuildProfile::Release
    );
    assert_eq!(
        resolve_build_profile(true, true, SizeProfileMode::Release, BuildTarget::IosSim, true),
        BuildProfile::NvSize
    );
    // Debug App Clip stays on Debug profile.
    assert_eq!(
        resolve_build_profile(false, false, SizeProfileMode::Auto, BuildTarget::IosSim, true),
        BuildProfile::Debug
    );
    // Standalone release App Clip keeps wire=off under WireMode::Auto.
    assert!(!resolve_wire_enabled(None, WireMode::Auto, true, false).unwrap());
    assert!(resolve_wire_enabled(None, WireMode::Auto, true, true).unwrap());
}

#[test]
fn app_clip_static_leaf_forwards_merged_features_and_custom_profile() {
    let app = sample_app();
    let clip = AppleAppClipSection {
        no_default_features: true,
        features: vec!["clip".into(), "shared".into()],
        profile: Some("clip-opt".into()),
        ..Default::default()
    };
    let cli = AppFeatureSelection {
        no_default_features: false,
        features: &["shared".into(), "extra-cli".into()],
    };
    let (ndf, feats) = merge_app_clip_features(&clip, cli);
    assert!(ndf);
    assert_eq!(feats, vec!["clip", "shared", "extra-cli"]);
    assert!(app_clip_has_distinct_rust_config(&clip, cli));

    let leaf = app_clip_static_leaf_spec(
        &app,
        None,
        Path::new("/opt/sdk"),
        &clip,
        false,
        ndf,
        &feats,
        BuildProfile::NvSize,
        IOS_SIM_RUST_TARGET,
        BTreeMap::new(),
    );
    let layout = static_leaf_layout(&leaf);
    let toml = render_static_leaf_cargo_toml(&leaf, &layout);
    assert!(toml.contains("default-features = false"), "{toml}");
    assert!(toml.contains("features = [\"clip\", \"shared\", \"extra-cli\"]"), "{toml}");
    assert!(toml.contains("[profile.clip-opt]\ninherits = \"release\""), "{toml}");

    // Custom [apple.app_clip].profile takes precedence over NvSize on release builds.
    let artifact = static_leaf_artifact_spec(&leaf, &layout);
    let args = artifact.cargo_args();
    assert!(args.windows(2).any(|w| w == ["--profile", "clip-opt"]), "{args:?}");
    assert!(!args.iter().any(|a| a == "nv-size"), "{args:?}");
    assert!(
        static_leaf_expected_archive_path(&leaf, &layout)
            .to_string_lossy()
            .replace('\\', "/")
            .contains("/clip-opt/"),
    );

    // Without custom profile, release App Clip uses nv-size.
    let default_clip = AppleAppClipSection {
        no_default_features: true,
        features: vec!["clip".into()],
        ..Default::default()
    };
    let nv_leaf = app_clip_static_leaf_spec(
        &app,
        None,
        Path::new("/opt/sdk"),
        &default_clip,
        false,
        true,
        &default_clip.features,
        BuildProfile::NvSize,
        IOS_SIM_RUST_TARGET,
        BTreeMap::new(),
    );
    let nv_args = static_leaf_artifact_spec(&nv_leaf, &static_leaf_layout(&nv_leaf)).cargo_args();
    assert!(nv_args.windows(2).any(|w| w == ["--profile", "nv-size"]), "{nv_args:?}");
}

#[test]
fn app_clip_dry_run_auto_prunes_modules_and_uses_static_nv_size() {
    let tmp = tempdir().unwrap();
    let (app_dir, sdk) = create_clip_fixture(tmp.path(), None);

    let clip_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir.clone()),
            target: Some("ios-sim".into()),
            sdk_root: Some(sdk.clone()),
            release: true,
            app_clip: true,
            dry_run: true,
            ..Default::default()
        },
        tmp.path(),
    )
    .expect("clip dry-run plan");

    assert!(clip_plan.contains("profile:  nv-size"), "{clip_plan}");
    assert!(clip_plan.contains("wire:     off"), "{clip_plan}");
    assert!(clip_plan.contains("link:     static"), "{clip_plan}");
    assert!(clip_plan.contains("modules:  linking"), "camera should be pruned: {clip_plan}");
    assert!(!clip_plan.contains("camera"), "camera must not appear in -DNV_MODULES: {clip_plan}");
    assert!(clip_plan.contains("-DNV_STATIC_APP=1"), "{clip_plan}");
    assert!(clip_plan.contains("ClipDemoClip.app"), "{clip_plan}");
    assert!(!clip_plan.contains("libnv_app.dylib"), "static App Clip has no dylib: {clip_plan}");

    // Full app (without --app-clip) keeps both camera and linking.
    let full_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir),
            target: Some("ios-sim".into()),
            sdk_root: Some(sdk),
            release: true,
            app_clip: false,
            dry_run: true,
            ..Default::default()
        },
        tmp.path(),
    )
    .expect("full dry-run plan");
    assert!(full_plan.contains("profile:  release"), "{full_plan}");
    assert!(full_plan.contains("modules:  camera+linking"), "{full_plan}");
}

#[test]
fn app_clip_explicit_modules_override_takes_precedence() {
    let tmp = tempdir().unwrap();
    let (app_dir, sdk) = create_clip_fixture(tmp.path(), Some(&["haptics"]));

    let plan = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir),
            target: Some("ios-sim".into()),
            sdk_root: Some(sdk),
            release: true,
            app_clip: true,
            dry_run: true,
            profile_args: BuildProfileCliArgs::default(),
            ..Default::default()
        },
        tmp.path(),
    )
    .expect("explicit modules dry-run plan");

    assert!(plan.contains("modules:  haptics"), "{plan}");
    assert!(plan.contains("-DNV_MODULES=haptics"), "{plan}");
    assert!(!plan.contains("linking"), "{plan}");
}

#[test]
fn app_clip_separate_package_resolves_manifest_dir_and_validates_rlib() {
    let tmp = tempdir().unwrap();
    let sdk = create_fake_sdk(tmp.path());

    // Workspace with main app (rlib + cdylib) and two separate App Clip crates:
    // `clip-rlib` (valid for static linking) and `clip-cdylib-only` (missing rlib).
    let ws = tmp.path().join("ws");
    let main_dir = ws.join("main-app");
    let clip_rlib_dir = ws.join("clip-rlib");
    let clip_dyn_dir = ws.join("clip-dyn");
    for d in [&main_dir, &clip_rlib_dir, &clip_dyn_dir] {
        fs::create_dir_all(d.join("src")).unwrap();
        fs::write(d.join("src/lib.rs"), "").unwrap();
    }
    fs::write(
        ws.join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"main-app\", \"clip-rlib\", \"clip-dyn\"]\n\n\
         [profile.clip-opt]\ninherits = \"release\"\nopt-level = \"z\"\n",
    )
    .unwrap();
    fs::write(
        main_dir.join("Cargo.toml"),
        "[package]\nname = \"main-app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n",
    )
    .unwrap();
    fs::write(
        clip_rlib_dir.join("Cargo.toml"),
        "[package]\nname = \"clip-rlib\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [lib]\ncrate-type = [\"cdylib\", \"rlib\"]\n",
    )
    .unwrap();
    fs::write(
        clip_dyn_dir.join("Cargo.toml"),
        "[package]\nname = \"clip-dyn\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
         [lib]\ncrate-type = [\"cdylib\"]\n",
    )
    .unwrap();

    // 1. Separate clip package with rlib + custom profile -> static link points at `clip-rlib`'s dir.
    fs::write(
        main_dir.join("nativeview.toml"),
        "[app]\nname = \"MainApp\"\nid = \"org.nativeview.mainapp\"\n\n\
         [apple.app_clip]\nname = \"MainApp Clip\"\npackage = \"clip-rlib\"\nprofile = \"clip-opt\"\n",
    )
    .unwrap();
    let plan_rlib = run_build_command(
        AppBuildOptions {
            app_path: Some(main_dir.clone()),
            target: Some("ios-sim".into()),
            sdk_root: Some(sdk.clone()),
            release: true,
            app_clip: true,
            dry_run: true,
            ..Default::default()
        },
        &ws,
    )
    .expect("separate rlib clip dry-run");
    assert!(plan_rlib.contains("link:     static"), "{plan_rlib}");
    assert!(plan_rlib.replace('\\', "/").contains("nv-static-app/clip-rlib-"), "{plan_rlib}");
    assert!(plan_rlib.contains("--profile clip-opt"), "{plan_rlib}");

    // 2. Separate clip package without rlib -> auto falls back to dynamic; `--link static` errors.
    fs::write(
        main_dir.join("nativeview.toml"),
        "[app]\nname = \"MainApp\"\nid = \"org.nativeview.mainapp\"\n\n\
         [apple.app_clip]\nname = \"MainApp Clip\"\npackage = \"clip-dyn\"\n",
    )
    .unwrap();
    let plan_fallback = run_build_command(
        AppBuildOptions {
            app_path: Some(main_dir.clone()),
            target: Some("ios-sim".into()),
            sdk_root: Some(sdk.clone()),
            release: true,
            app_clip: true,
            dry_run: true,
            ..Default::default()
        },
        &ws,
    )
    .expect("separate cdylib-only clip auto fallback");
    assert!(plan_fallback.contains("link:     dynamic"), "{plan_fallback}");

    let err = run_build_command(
        AppBuildOptions {
            app_path: Some(main_dir),
            target: Some("ios-sim".into()),
            sdk_root: Some(sdk),
            release: true,
            app_clip: true,
            dry_run: true,
            profile_args: BuildProfileCliArgs { link: Some("static".into()), ..Default::default() },
            ..Default::default()
        },
        &ws,
    )
    .unwrap_err();
    assert!(err.contains("clip-dyn") && err.contains("rlib"), "err: {err}");
}

#[test]
fn ios_device_separates_main_profile_from_clip_profile_and_syncs_dry_run_plan() {
    let tmp = tempdir().unwrap();
    let (app_dir, sdk) = create_clip_fixture(tmp.path(), None);

    // 1. `--target ios --release --archive`: main app stays `Release`, embedded App Clip uses `NvSize`,
    //    static linking omits `-p nativeview-runtime`, and `libnv_ios_clip_host.a` is planned.
    let archive_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir.clone()),
            target: Some("ios".into()),
            sdk_root: Some(sdk.clone()),
            release: true,
            archive: true,
            dry_run: true,
            ..Default::default()
        },
        tmp.path(),
    )
    .expect("ios archive dry-run plan");

    assert!(archive_plan.contains("profile:  release"), "main app must stay Release:\n{archive_plan}");
    assert!(archive_plan.contains("link:     static"), "{archive_plan}");
    assert!(!archive_plan.contains("-p nativeview-runtime"), "static link must omit runtime build:\n{archive_plan}");
    assert!(archive_plan.contains("clip_leaf "), "embedded clip leaf expected:\n{archive_plan}");
    assert!(archive_plan.contains("--profile nv-size"), "embedded clip must use nv-size:\n{archive_plan}");
    assert!(archive_plan.contains("libnv_ios_clip_host.a"), "distinct clip host expected:\n{archive_plan}");
    assert!(archive_plan.contains("bundle_id org.nativeview.clipdemo\n"), "{archive_plan}");

    // 2. `--target ios --release --app-clip`: still does NOT force `NvSize` onto the main app,
    //    uses `resolved_app_clip_id` for `bundle_id`, and keeps embedded App Clip on `NvSize`.
    let clip_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir),
            target: Some("ios".into()),
            sdk_root: Some(sdk),
            release: true,
            app_clip: true,
            dry_run: true,
            ..Default::default()
        },
        tmp.path(),
    )
    .expect("ios --app-clip dry-run plan");

    assert!(clip_plan.contains("profile:  release"), "main app must not be forced to nv-size:\n{clip_plan}");
    assert!(clip_plan.contains("--profile nv-size"), "clip target must use nv-size:\n{clip_plan}");
    assert!(clip_plan.contains("bundle_id org.nativeview.clipdemo.Clip\n"), "{clip_plan}");
}

#[test]
fn app_clip_feature_comparison_is_order_insensitive_and_custom_lib_name_flows_to_specs() {
    // Order-insensitive feature comparison in `app_clip_has_distinct_rust_config`.
    let clip_same = AppleAppClipSection {
        no_default_features: false,
        features: vec!["beta".into(), "alpha".into()],
        ..Default::default()
    };
    let cli_reordered = AppFeatureSelection {
        no_default_features: false,
        features: &["alpha".into(), "beta".into()],
    };
    assert!(!app_clip_has_distinct_rust_config(&clip_same, cli_reordered));

    // Separate clip crate with custom `[lib] name` propagates `manifest_path` and `lib_name`
    // into sim/device cdylib specs and `build-rust-app-clip.sh`.
    let app = sample_app();
    let resolved = super::clip::ResolvedAppClipCrate {
        package_name: "demo-clip-pkg".into(),
        manifest_path: PathBuf::from("/opt/demo/clip/Cargo.toml"),
        manifest_dir: PathBuf::from("/opt/demo/clip"),
        lib_name: "custom_clip_lib".into(),
        has_rlib: false,
        host_modules: vec!["linking".into()],
    };
    let clip = AppleAppClipSection {
        package: Some("demo-clip-pkg".into()),
        profile: Some("nv-size".into()),
        ..Default::default()
    };
    let sim_spec = super::ios_bundle::ios_sim_app_clip_cdylib_spec(
        &app,
        Some(&resolved),
        &clip,
        BuildProfile::Release,
        AppFeatureSelection::default(),
        None,
        "17.0",
    );
    assert_eq!(sim_spec.manifest_path, Some(PathBuf::from("/opt/demo/clip/Cargo.toml")));
    assert_eq!(sim_spec.artifact_name, "custom_clip_lib");
    let sim_args = sim_spec.cargo_args();
    assert!(sim_args.iter().any(|a| a == "profile.nv-size.lto=\"fat\""), "{sim_args:?}");

    let dev_spec = super::ios_device::ios_device_app_clip_cdylib_spec(
        &app,
        Some(&resolved),
        &clip,
        BuildProfile::Release,
        AppFeatureSelection::default(),
        None,
        "17.0",
    );
    assert_eq!(dev_spec.manifest_path, Some(PathBuf::from("/opt/demo/clip/Cargo.toml")));
    assert_eq!(dev_spec.artifact_name, "custom_clip_lib");
    let dev_args = dev_spec.cargo_args();
    assert!(dev_args.iter().any(|a| a == "profile.nv-size.strip=\"symbols\""), "{dev_args:?}");
}
