//! Mobile (iOS Simulator, iOS Archive/Export), Web bundle, and Linux DE detection tests split
//! out of `app_build_tests.rs` to stay below the 650-line file invariant.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::NvManifest;

use super::host_cache::HostShell;
use super::pipeline::{
    detect_linux_default_shell_from, resolve_target_and_shell_with_linux_default,
    run_build_command, AppBuildOptions, BuildTarget,
};
use super::web_bundle::{build_web_app, copy_file_ensuring_parent, stage_app_assets};
use crate::cargo_env::{self, AppContext, BuildProfile, NvSdkRoot};

#[test]
fn ios_sim_device_selection_and_gui_fallback_cover_all_modes() {
    use super::apple::ios_bundle::{
        ios_sim_cmake_configure_args, ios_sim_host_cache_dir, resolve_simulator_gui_app,
        select_simulator_device, SimulatorGuiApp,
    };

    let sample_json = r#"{
      "devices": {
        "com.apple.CoreSimulator.SimRuntime.tvOS-18-0": [
          {"udid": "TV-1", "name": "Apple TV", "state": "Booted", "isAvailable": true}
        ],
        "com.apple.CoreSimulator.SimRuntime.iOS-18-2": [
          {"udid": "OLD-IPAD", "name": "iPad Air", "state": "Shutdown", "isAvailable": true},
          {"udid": "DUP-OLD", "name": "iPhone 16 Pro", "state": "Shutdown", "isAvailable": true}
        ],
        "com.apple.CoreSimulator.SimRuntime.iOS-18-10": [
          {"udid": "DUP-NEW", "name": "iPhone 16 Pro", "state": "Shutdown", "isAvailable": true},
          {"udid": "BOOT-IPAD", "name": "iPad Pro", "state": "Booted", "isAvailable": true}
        ],
        "com.apple.CoreSimulator.SimRuntime.iOS-27-0": [
          {"udid": "NEW-IPHONE", "name": "iPhone 17 Pro", "state": "Shutdown", "isAvailable": true},
          {"udid": "UNAVAIL", "name": "iPhone 17 Max", "state": "Shutdown", "isAvailable": false}
        ]
      }
    }"#;

    // Booted iPad wins over shutdown iPhone when no iPhone is booted.
    assert_eq!(select_simulator_device(sample_json, None).unwrap().udid, "BOOT-IPAD");

    // Numeric runtime sort: iOS-18-10 > iOS-18-2 for duplicate `--device "iPhone 16 Pro"`.
    assert_eq!(
        select_simulator_device(sample_json, Some("iPhone 16 Pro")).unwrap().udid,
        "DUP-NEW"
    );

    // Booted duplicate beats shutdown newer duplicate for explicit `--device`.
    let dup_booted_old = sample_json.replace(
        r#"{"udid": "DUP-OLD", "name": "iPhone 16 Pro", "state": "Shutdown""#,
        r#"{"udid": "DUP-OLD", "name": "iPhone 16 Pro", "state": "Booted""#,
    );
    assert_eq!(
        select_simulator_device(&dup_booted_old, Some("iPhone 16 Pro")).unwrap().udid,
        "DUP-OLD"
    );
    // And default prefers booted iPhone over booted iPad.
    assert_eq!(select_simulator_device(&dup_booted_old, None).unwrap().udid, "DUP-OLD");

    // Exact UDID and case-insensitive substring queries work.
    assert_eq!(select_simulator_device(sample_json, Some("NEW-IPHONE")).unwrap().name, "iPhone 17 Pro");
    assert_eq!(select_simulator_device(sample_json, Some("ipad air")).unwrap().udid, "OLD-IPAD");
    assert!(select_simulator_device(sample_json, Some("iPhone 99")).is_err());

    // When none booted, picks newest available iPhone.
    let none_booted = sample_json.replace("\"Booted\"", "\"Shutdown\"");
    assert_eq!(select_simulator_device(&none_booted, None).unwrap().udid, "NEW-IPHONE");

    // Xcode 27 Simulator.app -> DeviceHub.app -> OpenByName fallback.
    let tmp = std::env::temp_dir().join(format!("nv-ios-gui-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let dev_dir = tmp.join("Xcode.app/Contents/Developer");
    std::fs::create_dir_all(&dev_dir).unwrap();
    assert_eq!(resolve_simulator_gui_app(Some(&dev_dir)), SimulatorGuiApp::OpenByName);

    let hub = tmp.join("Xcode.app/Contents/Applications/DeviceHub.app");
    std::fs::create_dir_all(&hub).unwrap();
    assert_eq!(resolve_simulator_gui_app(Some(&dev_dir)), SimulatorGuiApp::DeviceHubApp(hub));

    let sim = dev_dir.join("Applications/Simulator.app");
    std::fs::create_dir_all(&sim).unwrap();
    assert_eq!(resolve_simulator_gui_app(Some(&dev_dir)), SimulatorGuiApp::SimulatorApp(sim));
    let _ = std::fs::remove_dir_all(&tmp);

    // Cache dir isolates `min_ios` + CMake configure args lock (including Apple Clang pins).
    let mods = vec!["camera".to_owned()];
    assert_eq!(
        ios_sim_host_cache_dir(Path::new("/tmp/t"), BuildProfile::Debug, true, None, "17.0", &mods),
        PathBuf::from("/tmp/t/nv-hosts/ios-sim-shell-debug-ios17.0-camera")
    );
    assert_ne!(
        ios_sim_host_cache_dir(Path::new("/tmp/t"), BuildProfile::Debug, true, None, "17.0", &mods),
        ios_sim_host_cache_dir(Path::new("/tmp/t"), BuildProfile::Debug, true, None, "18.0", &mods)
    );
    let cfg = ios_sim_cmake_configure_args(
        Path::new("/sdk/hosts/ios-shell"),
        Path::new("/tmp/b"),
        BuildProfile::Debug,
        &mods,
        Path::new("/tmp/t/aarch64-apple-ios-sim/debug/libnv_runtime.a"),
        false,
        "17.0",
        true,
    );
    assert!(cfg.contains(&"-DCMAKE_SYSTEM_NAME=iOS".to_owned()));
    assert!(cfg.contains(&"-DCMAKE_OSX_SYSROOT=iphonesimulator".to_owned()));
    assert!(cfg.contains(&"-DCMAKE_OSX_ARCHITECTURES=arm64".to_owned()));
    assert!(cfg.contains(&"-DCMAKE_OSX_DEPLOYMENT_TARGET=17.0".to_owned()));
    assert!(cfg.contains(&"-DCMAKE_C_COMPILER=/usr/bin/clang".to_owned()));
    assert!(cfg.contains(&"-DCMAKE_OBJCXX_COMPILER=/usr/bin/clang++".to_owned()));
    assert!(cfg.contains(&"-DNV_SKIP_CODEGEN=ON".to_owned()));
    assert!(cfg.contains(&"-DNV_MODULES=camera".to_owned()));

    #[cfg(target_os = "macos")]
    {
        use super::apple::ios_bundle::package_ios_sim_app_bundle;
        use nativeview_cli::manifest::ManifestAppInfo;

        let pkg_tmp =
            std::env::temp_dir().join(format!("nv-ios-pkg-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&pkg_tmp);
        std::fs::create_dir_all(&pkg_tmp).unwrap();
        let fake_bin = Path::new("/usr/bin/true");
        let manifest = NvManifest::parse_toml(
            r#"
[app]
name = "Pkg Test"
id = "io.github.nativeview.pkg.test"
executable = "PkgTest"
[apple.entitlements]
"com.apple.security.device.camera" = true
"#,
        )
        .unwrap();
        let info = ManifestAppInfo {
            package_name: "pkg-test".into(),
            package_version: "0.1.0".into(),
            lib_name: "pkg_test".into(),
        };
        let signing = crate::build::signing::apple::ResolvedAppleSigning {
            platform: crate::build::signing::apple::ApplePlatform::IosSim,
            mode: crate::build::signing::apple::ResolvedAppleMode::Adhoc,
            team_id: None,
            provisioning_profile: None,
            entitlements_file: None,
            notarize: None,
        };
        let out = package_ios_sim_app_bundle(
            &pkg_tmp,
            &pkg_tmp,
            &manifest,
            &info,
            fake_bin,
            None,
            &signing,
            false,
            false,
            None,
        )
        .expect("pair-only package_ios_sim_app_bundle must succeed on macOS");
        assert!(out.dylib_path.is_none());
        let plist = std::fs::read_to_string(&out.plist_path).unwrap();
        assert!(plist.contains("<string>NvIosSceneDelegate</string>"));
        assert!(plist.contains("<key>UILaunchScreen</key>"));
        assert!(plist.contains("<string>nv</string>"));
        assert!(plist.contains("<key>NSLocalNetworkUsageDescription</key>"));
        let _ = std::fs::remove_dir_all(&pkg_tmp);
    }
}

#[test]
fn web_bundle_errors_without_web_feature_or_missing_assets() {
    let app = AppContext {
        manifest_path: PathBuf::from("/opt/app/Cargo.toml"),
        manifest_dir: PathBuf::from("/opt/app"),
        workspace_root: PathBuf::from("/opt/app"),
        target_directory: PathBuf::from("/opt/app/target"),
        package_id: "app@0.1.0".into(),
        package_name: "no-web-app".into(),
        package_version: "0.1.0".into(),
        lib_name: "no_web_app".into(),
        has_rlib: false,
        has_web_feature: false,
        has_wasm_guest_feature: false,
        dev_features: Vec::new(),
        dev_feature_packages: Vec::new(),
        has_lockfile: false,
        host_modules: Vec::new(),
        module_permissions: Vec::new(),
        path_deps: Vec::new(),
        library_roots: Vec::new(),
    };
    let err = build_web_app(
        &app,
        Some(&NvSdkRoot(PathBuf::from("/opt/nv"))),
        &NvManifest::default(),
        Path::new("/tmp/out"),
        BuildProfile::Debug,
        nativeview_cli::manifest::WebEngine::Wasm,
        &[],
    )
    .expect_err("must reject package without [features] web");
    assert!(err.contains("web"), "got: {err}");

    let missing_err =
        copy_file_ensuring_parent(Path::new("/tmp/nv-does-not-exist-xyz"), Path::new("/tmp/dst"))
            .expect_err("must reject missing web asset");
    assert!(missing_err.contains("required asset not found"), "got: {missing_err}");
}

#[test]
fn web_stage_copies_the_app_assets_dir_for_asset_uris() {
    let base = std::env::temp_dir().join(format!("nv_stage_app_assets_{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let (app, stage) = (base.join("app"), base.join("stage"));
    fs::create_dir_all(app.join("assets/icons/nested")).expect("app assets");
    fs::write(app.join("assets/icons/a b.png"), "png").expect("asset");
    fs::write(app.join("assets/icons/nested/x.svg"), "svg").expect("nested asset");
    fs::create_dir_all(&stage).expect("stage");

    stage_app_assets(&app, &stage).expect("stage assets");
    assert_eq!(fs::read_to_string(stage.join("assets/icons/a b.png")).expect("copied"), "png");
    assert_eq!(fs::read_to_string(stage.join("assets/icons/nested/x.svg")).expect("copied"), "svg");
    let bare = base.join("bare");
    fs::create_dir_all(&bare).expect("bare");
    stage_app_assets(&bare, &stage.join("bare-out")).expect("no assets is fine");
    assert!(!stage.join("bare-out").exists());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn linux_de_detection_matrix_and_shell_override_precedence() {
    for xdg in [
        "KDE",
        "kde",
        "plasma",
        "Plasma",
        "plasma5",
        "plasma6",
        "plasma-wayland",
        "kde-plasma",
        "LXQt",
        "Trinity",
        "unknown:KDE",
        "  : Plasma : GNOME ",
    ] {
        assert_eq!(
            detect_linux_default_shell_from(Some(xdg), None),
            HostShell::Qt,
            "expected Qt for XDG_CURRENT_DESKTOP={xdg:?}"
        );
    }

    for xdg in [
        "GNOME",
        "ubuntu:GNOME",
        "ubuntu",
        "Cinnamon",
        "X-Cinnamon",
        "MATE",
        "XFCE",
        "xfce4",
        "Pantheon",
        "Budgie:GNOME",
        "budgie-desktop",
        "Unity",
        "LXDE",
        "gnome-flashback:GNOME",
        "gnome-classic",
    ] {
        assert_eq!(
            detect_linux_default_shell_from(Some(xdg), None),
            HostShell::Gtk,
            "expected Gtk for XDG_CURRENT_DESKTOP={xdg:?}"
        );
    }

    assert_eq!(
        detect_linux_default_shell_from(None, Some("/usr/share/xsessions/plasma")),
        HostShell::Qt
    );
    assert_eq!(
        detect_linux_default_shell_from(Some("Hyprland"), Some("/usr/share/xsessions/plasma6")),
        HostShell::Qt
    );
    assert_eq!(
        detect_linux_default_shell_from(None, Some("/usr/share/wayland-sessions/gnome-wayland")),
        HostShell::Gtk
    );
    assert_eq!(
        detect_linux_default_shell_from(Some(""), Some("xfce")),
        HostShell::Gtk
    );

    for (xdg, sess) in [
        (None, None),
        (Some(""), Some("")),
        (Some("Hyprland"), None),
        (Some("sway"), Some("/usr/share/wayland-sessions/sway")),
        (Some("i3"), Some("i3")),
        (Some("niri"), None),
        (Some("unknown-de"), Some("unknown-session")),
    ] {
        assert_eq!(
            detect_linux_default_shell_from(xdg, sess),
            HostShell::Skia,
            "expected Skia fallback for xdg={xdg:?} sess={sess:?}"
        );
    }

    let empty_manifest = NvManifest::default();
    let pinned_manifest = NvManifest::parse_toml("[app.shell]\nlinux = \"gtk\"\n").unwrap();

    assert_eq!(
        resolve_target_and_shell_with_linux_default(
            Some("linux"),
            None,
            &empty_manifest,
            || detect_linux_default_shell_from(Some("KDE"), None),
        )
        .unwrap(),
        (BuildTarget::Linux, Some(HostShell::Qt))
    );
    assert_eq!(
        resolve_target_and_shell_with_linux_default(
            Some("linux"),
            None,
            &empty_manifest,
            || detect_linux_default_shell_from(Some("Hyprland"), None),
        )
        .unwrap(),
        (BuildTarget::Linux, Some(HostShell::Skia))
    );
    assert_eq!(
        resolve_target_and_shell_with_linux_default(
            Some("linux"),
            None,
            &pinned_manifest,
            || unreachable!("manifest [app.shell].linux must skip DE detection"),
        )
        .unwrap(),
        (BuildTarget::Linux, Some(HostShell::Gtk))
    );
    assert_eq!(
        resolve_target_and_shell_with_linux_default(
            Some("linux"),
            Some("qt"),
            &pinned_manifest,
            || unreachable!("explicit --shell must skip DE detection"),
        )
        .unwrap(),
        (BuildTarget::Linux, Some(HostShell::Qt))
    );
}

#[test]
fn ios_archive_upload_build_number_and_asc_auth_dry_run_plan() {
    let root = cargo_env::find_workspace_root();
    let scene_dir = root.join("packages/modules/app-scene/example");

    let archive_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            target: Some("ios".into()),
            sdk_root: Some(root.clone()),
            team: Some("A1B2C3D4E5".into()),
            release: true,
            build_number: Some("20260416.1".into()),
            archive: true,
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("ios --archive --build-number dry-run");
    assert!(archive_plan.contains("build_num 20260416.1"), "plan:\n{archive_plan}");
    assert!(archive_plan.contains("[4/4] xcodebuild archive"), "plan:\n{archive_plan}");
    assert!(archive_plan.contains("-archivePath"), "plan:\n{archive_plan}");
    assert!(archive_plan.contains(".xcarchive"), "plan:\n{archive_plan}");
    assert!(archive_plan.contains("NV_SKIP_CARGO_PHASE=1 archive"), "plan:\n{archive_plan}");

    let upload_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            target: Some("ios".into()),
            sdk_root: Some(root.clone()),
            team: Some("A1B2C3D4E5".into()),
            release: true,
            build_number: Some("42".into()),
            upload: true,
            asc_key_path: Some(PathBuf::from("/tmp/AuthKey_ABC123.p8")),
            asc_key_id: Some("ABC123DEF4".into()),
            asc_issuer_id: Some("11111111-2222-3333-4444-555555555555".into()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("ios --upload dry-run");
    assert!(upload_plan.contains("build_num 42"), "plan:\n{upload_plan}");
    assert!(upload_plan.contains("[4/5] xcodebuild archive"), "plan:\n{upload_plan}");
    assert!(
        upload_plan.contains("[5/5] xcodebuild -exportArchive (upload -> App Store Connect)"),
        "plan:\n{upload_plan}"
    );
    assert!(
        upload_plan.contains("ExportOptions.plist (method=app-store-connect, destination=upload)"),
        "plan:\n{upload_plan}"
    );
    assert!(
        upload_plan.contains("-authenticationKeyPath /tmp/AuthKey_ABC123.p8"),
        "plan:\n{upload_plan}"
    );
    assert!(upload_plan.contains("-authenticationKeyID ABC123DEF4"), "plan:\n{upload_plan}");
    assert!(
        upload_plan.contains("-authenticationKeyIssuerID 11111111-2222-3333-4444-555555555555"),
        "plan:\n{upload_plan}"
    );

    let export_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            target: Some("ios".into()),
            sdk_root: Some(root.clone()),
            team: Some("A1B2C3D4E5".into()),
            release: true,
            export: Some("ad-hoc".into()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("ios --export ad-hoc dry-run");
    assert!(
        export_plan.contains("[5/5] xcodebuild -exportArchive (method=ad-hoc)"),
        "plan:\n{export_plan}"
    );
    assert!(
        export_plan.contains("ExportOptions.plist (method=ad-hoc, destination=export)"),
        "plan:\n{export_plan}"
    );
    assert!(export_plan.contains("-exportPath"), "plan:\n{export_plan}");

    let internal_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir),
            target: Some("ios".into()),
            sdk_root: Some(root.clone()),
            team: Some("A1B2C3D4E5".into()),
            release: true,
            upload: true,
            dry_run: true,
            profile_args: super::options::BuildProfileCliArgs {
                internal_only: true,
                ..Default::default()
            },
            ..Default::default()
        },
        &root,
    )
    .expect("ios --upload --internal-only dry-run");
    assert!(
        internal_plan.contains(
            "ExportOptions.plist (method=app-store-connect, destination=upload, testFlightInternalTestingOnly=true)"
        ),
        "plan:\n{internal_plan}"
    );
}
