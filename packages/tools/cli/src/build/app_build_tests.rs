//! Unit tests for `nv build` / `nv run` host cache, macOS bundle IDs, and dry-run planning.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_test_support::slashes;
use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

use super::host_cache::{
    cmake_configure_args, host_cache_dir, locate_cmake_shell_binary, modules_cache_key,
    reset_stale_cmake_cache, select_windows_implib, should_use_ninja_for_host, HostShell,
};
use super::apple::macos_bundle::{macos_bundle_id, should_direct_exec_macos};
use super::pipeline::{
    resolve_target_and_shell, resolved_out_dir, run_build_command, run_run_command,
    AppBuildOptions, AppRunOptions, BuildTarget,
};
use super::options::desktop_shell_launch_args;
use crate::cargo_env::{self, BuildProfile};
use crate::static_http::mime_type_for;

#[test]
fn host_cache_dir_and_cmake_args_encode_modules_and_zero_recursive_cargo() {
    assert_eq!(modules_cache_key(&[]), "base");
    assert_eq!(modules_cache_key(&["blur".into(), "camera".into()]), "blur+camera");
    let many: Vec<String> = [
        "button", "camera", "canvas", "charts", "checkbox", "color-picker", "date-picker",
        "date-text", "gauge", "image", "progress", "segmented-control", "select", "slider",
        "stepper", "svg", "text-input", "time-picker", "toggle",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let compact = modules_cache_key(&many);
    assert!(compact.starts_with("19mod-"), "got: {compact}");
    assert_eq!(compact.len(), "19mod-".len() + 16);
    assert_eq!(compact, modules_cache_key(&many));

    let cache = host_cache_dir(
        Path::new("/opt/nv/target"),
        HostShell::Macos,
        BuildProfile::Debug,
        true,
        None,
        &["camera".into()],
    );
    assert_eq!(cache, PathBuf::from("/opt/nv/target/nv-hosts/macos-debug-camera"));

    let args = cmake_configure_args(
        Path::new("/opt/nv/hosts/macos-shell"),
        &cache,
        HostShell::Macos,
        BuildProfile::Debug,
        &["blur".into(), "camera".into()],
        Path::new("/opt/nv/target/debug/libnv_runtime.a"),
        false,
        None,
        true,
        true,
    );
    assert!(args.contains(&"-G".to_owned()));
    assert!(args.contains(&"Ninja".to_owned()));
    assert!(args.contains(&"-DNV_SKIP_CODEGEN=ON".to_owned()));
    assert!(args.contains(&"-DNV_RUNTIME_PREBUILT_LIB=/opt/nv/target/debug/libnv_runtime.a".to_owned()));
    assert!(args.contains(&"-DNV_HOST_SANITIZE=OFF".to_owned()));
    assert!(args.contains(&"-DNV_MODULES=blur;camera".to_owned()));
    assert!(args.contains(&"-DCMAKE_C_COMPILER=/usr/bin/clang".to_owned()));
    assert!(args.contains(&"-DCMAKE_CXX_COMPILER=/usr/bin/clang++".to_owned()));

    let win_args = cmake_configure_args(
        Path::new("/opt/nv/hosts/windows-shell"),
        Path::new("/opt/nv/target/nv-hosts/windows-release-base"),
        HostShell::Windows,
        BuildProfile::Release,
        &[],
        Path::new("/opt/nv/target/release/nv_runtime.lib"),
        false,
        Some((
            Path::new("/opt/nv/target/release/nativeview_accessibility_windows.dll"),
            Path::new("/opt/nv/target/release/nativeview_accessibility_windows.dll.lib"),
        )),
        false,
        false,
    );
    assert!(win_args.contains(&"-DNV_MODULES=".to_owned()));
    assert!(win_args.contains(&"-DNV_A11Y_WIN_PREBUILT_DLL=/opt/nv/target/release/nativeview_accessibility_windows.dll".to_owned()));
    assert!(win_args.contains(&"-DNV_A11Y_WIN_PREBUILT_IMPLIB=/opt/nv/target/release/nativeview_accessibility_windows.dll.lib".to_owned()));
    assert!(!win_args.iter().any(|a| a.contains("/usr/bin/clang")));
}

#[test]
fn stale_cmake_cache_detection_and_multiconfig_binary_probe() {
    let tmp = std::env::temp_dir().join(format!("nv-host-cache-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let src_a = tmp.join("worktree-a/hosts/macos-shell");
    let src_b = tmp.join("worktree-b/hosts/macos-shell");
    let build_dir = tmp.join("build");
    fs::create_dir_all(&src_a).unwrap();
    fs::create_dir_all(&src_b).unwrap();
    fs::create_dir_all(build_dir.join("Release")).unwrap();
    fs::write(
        build_dir.join("CMakeCache.txt"),
        format!(
            "CMAKE_HOME_DIRECTORY:INTERNAL={}\nCMAKE_GENERATOR:INTERNAL=Ninja\n",
            src_a.display()
        ),
    )
    .unwrap();
    fs::write(build_dir.join("Release/nv_windows_shell.exe"), b"mz").unwrap();

    assert_eq!(
        locate_cmake_shell_binary(&build_dir, "nv_windows_shell", BuildProfile::Release, ".exe"),
        Some(build_dir.join("Release/nv_windows_shell.exe"))
    );
    assert!(!reset_stale_cmake_cache(&build_dir, &src_a, Some("Ninja")).unwrap());
    assert!(build_dir.exists());

    // Generator mismatch (cached Ninja vs non-Ninja VS generator) wipes stale cache.
    assert!(reset_stale_cmake_cache(&build_dir, &src_a, None).unwrap());
    assert!(!build_dir.exists());

    // Source directory mismatch wipes stale cache.
    fs::create_dir_all(&build_dir).unwrap();
    fs::write(
        build_dir.join("CMakeCache.txt"),
        format!("CMAKE_HOME_DIRECTORY:INTERNAL={}\nCMAKE_GENERATOR:INTERNAL=Ninja\n", src_a.display()),
    )
    .unwrap();
    assert!(reset_stale_cmake_cache(&build_dir, &src_b, Some("Ninja")).unwrap());
    assert!(!build_dir.exists());

    // Windows MSVC Ninja requires `cl.exe` on PATH; non-Windows only requires `ninja`.
    assert!(!should_use_ninja_for_host(true, true, false));
    assert!(should_use_ninja_for_host(true, true, true));
    assert!(should_use_ninja_for_host(false, true, false));

    // Windows implib selection prefers `.dll.lib` on MSVC and `.dll.a` on GNU.
    let lib_dir = tmp.join("winlibs");
    fs::create_dir_all(&lib_dir).unwrap();
    let msvc_lib = lib_dir.join("nativeview_accessibility_windows.dll.lib");
    let gnu_lib = lib_dir.join("libnativeview_accessibility_windows.dll.a");
    fs::write(&msvc_lib, b"lib").unwrap();
    fs::write(&gnu_lib, b"a").unwrap();
    let siblings = vec![gnu_lib.clone(), msvc_lib.clone()];
    assert_eq!(select_windows_implib(&siblings, &lib_dir, true), Some(msvc_lib));
    assert_eq!(select_windows_implib(&siblings, &lib_dir, false), Some(gnu_lib));
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn target_shell_validation_bundle_ids_and_launch_args() {
    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "NV Camera Demo"
id = "io.github.nativeview.camera.demo"
presence = "adaptive"
width = 920
height = 860

[app.shell]
linux = "skia"
"#,
    )
    .unwrap();
    let info = ManifestAppInfo::new("nativeview-example-camera-demo", "0.1.0", "nativeview_camera_demo");

    assert_eq!(macos_bundle_id(&manifest, &info, HostShell::Macos), "io.github.nativeview.camera.demo");
    assert_eq!(macos_bundle_id(&manifest, &info, HostShell::Skia), "io.github.nativeview.camera.demo.skia");

    assert_eq!(
        resolve_target_and_shell(Some("linux"), None, &manifest).unwrap(),
        (BuildTarget::Linux, Some(HostShell::Skia))
    );
    assert_eq!(
        resolve_target_and_shell(Some("linux"), Some("qt"), &manifest).unwrap(),
        (BuildTarget::Linux, Some(HostShell::Qt))
    );
    assert!(resolve_target_and_shell(Some("macos"), Some("gtk"), &manifest).is_err());
    assert!(resolve_target_and_shell(Some("web"), Some("skia"), &manifest).is_err());

    let out = resolved_out_dir(
        Path::new("/opt/nv/target"),
        "nativeview_camera_demo",
        BuildTarget::Macos,
        Some(HostShell::Skia),
        None,
        Path::new("/opt/nv"),
    );
    assert_eq!(out, PathBuf::from("/opt/nv/target/nv-apps/nativeview_camera_demo/macos-skia"));
    assert!(should_direct_exec_macos(true, &[]));
    assert!(should_direct_exec_macos(false, &["--screenshot".into(), "out.png".into()]));
    assert!(should_direct_exec_macos(false, &["--help".into()]));
    assert!(!should_direct_exec_macos(false, &["--width".into(), "800".into()]));
    assert_eq!(mime_type_for(Path::new("manifest.json")), "application/json; charset=utf-8");
    assert_eq!(mime_type_for(Path::new("app.webmanifest")), "application/json; charset=utf-8");

    let args = desktop_shell_launch_args(
        HostShell::Skia,
        Some(Path::new("/out/libnativeview_camera_demo.so")),
        &manifest,
        &["--backend".into(), "cpu".into()],
    );
    assert_eq!(
        args,
        vec![
            "--dylib",
            "/out/libnativeview_camera_demo.so",
            "--presence",
            "adaptive",
            "--width",
            "920",
            "--height",
            "860",
            "--no-ws",
            "--backend",
            "cpu",
        ]
    );
}

#[test]
fn dry_run_plans_for_real_examples_cover_all_desktop_and_web_targets() {
    let root = cargo_env::find_workspace_root();
    let camera_dir = root.join("packages/modules/camera/example");
    let scene_dir = root.join("packages/modules/app-scene/example");

    let cam_macos = run_build_command(
        AppBuildOptions {
            app_path: Some(camera_dir.clone()),
            package: None,
            target: Some("macos".into()),
            shell: Some("macos".into()),
            kit: None,
            platforms: None,
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("camera macos dry-run");
    assert!(cam_macos.contains("camera"));
    assert!(cam_macos.contains("glass"));
    assert!(cam_macos.contains("svg"));
    assert!(cam_macos.contains("-DNV_MODULES="));
    assert!(cam_macos.contains("io.github.nativeview.camera.demo"));

    let cam_linux = run_run_command(
        AppRunOptions {
            app_path: Some(camera_dir.clone()),
            package: None,
            target: Some("linux".into()),
            shell: None,
            release: false,
            sdk_root: Some(root.clone()),
            http_port: 8090,
            direct: false,
            device: None,
            headless: false,
            pair_only: false,
            pair_uri: None,
            pair_dev: false,
            dry_run: true,
            shell_args: Vec::new(),
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("camera linux dry-run");
    assert!(cam_linux.contains("shell=skia"));
    assert!(cam_linux.contains("--width 920 --height 860 --no-ws"));

    let cam_macos_direct = run_run_command(
        AppRunOptions {
            app_path: Some(camera_dir.clone()),
            package: None,
            target: Some("macos".into()),
            shell: Some("skia".into()),
            release: false,
            sdk_root: Some(root.clone()),
            http_port: 8090,
            direct: false,
            device: None,
            headless: false,
            pair_only: false,
            pair_uri: None,
            pair_dev: false,
            dry_run: true,
            shell_args: vec!["--screenshot".into(), "out.png".into()],
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("camera macos screenshot direct dry-run");
    assert!(cam_macos_direct.contains("Contents/MacOS/NvCameraDemo --screenshot out.png"));
    assert!(!cam_macos_direct.contains("open -W -n"));

    let cam_ios = run_run_command(
        AppRunOptions {
            app_path: Some(camera_dir),
            package: None,
            target: Some("ios-sim".into()),
            shell: None,
            release: false,
            sdk_root: Some(root.clone()),
            http_port: 8090,
            direct: false,
            device: Some("iPhone 16 Pro".into()),
            headless: true,
            pair_only: false,
            pair_uri: None,
            pair_dev: false,
            dry_run: true,
            shell_args: Vec::new(),
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("camera ios-sim dry-run");
    assert!(cam_ios.contains("camera"));
    assert!(cam_ios.contains("glass"));
    assert!(cam_ios.contains("svg"));
    assert!(cam_ios.contains("--target aarch64-apple-ios-sim"));
    assert!(cam_ios.contains("-DCMAKE_SYSTEM_NAME=iOS"));
    assert!(cam_ios.contains("-DNV_MODULES="));
    assert!(cam_ios.contains("ios-sim-shell-debug-ios17.0-"));
    assert!(cam_ios.contains("-DCMAKE_C_COMPILER=/usr/bin/clang"));
    assert!(cam_ios.contains("NvCameraDemo.app/libnv_app.dylib"));
    assert!(cam_ios.contains("device   iPhone 16 Pro (headless=true)"));
    assert!(cam_ios.contains("xcrun simctl launch iPhone 16 Pro io.github.nativeview.camera.demo"));

    // `--pair-only` / `--pair-uri` / `--pair-dev` dry-run plans skip the app cdylib.
    let cam_pair_uri = run_run_command(
        AppRunOptions {
            app_path: Some(scene_dir.clone()),
            package: None,
            target: Some("ios-sim".into()),
            shell: None,
            release: false,
            sdk_root: Some(root.clone()),
            http_port: 8090,
            direct: false,
            device: None,
            headless: false,
            pair_only: false,
            pair_uri: Some("nv://pair?host=127.0.0.1:8092".into()),
            pair_dev: false,
            dry_run: true,
            shell_args: Vec::new(),
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("ios-sim --pair-uri dry-run");
    assert!(cam_pair_uri.contains("skip --pair-only"));
    assert!(!cam_pair_uri.contains("libnv_app.dylib"));
    assert!(cam_pair_uri.contains("SIMCTL_CHILD_NV_PAIR_CONNECT=nv://pair?host=127.0.0.1:8092"));

    let cam_pair_dev = run_run_command(
        AppRunOptions {
            app_path: Some(scene_dir.clone()),
            package: None,
            target: Some("ios-sim".into()),
            shell: None,
            release: false,
            sdk_root: Some(root.clone()),
            http_port: 8090,
            direct: false,
            device: None,
            headless: true,
            pair_only: false,
            pair_uri: None,
            pair_dev: true,
            dry_run: true,
            shell_args: Vec::new(),
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("ios-sim --pair-dev dry-run");
    assert!(cam_pair_dev.contains("skip --pair-only"));

    // Physical iPhone (`--target ios`) build & run dry-run plans.
    let ios_device_build = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            target: Some("ios".into()),
            sdk_root: Some(root.clone()),
            team: Some("A1B2C3D4E5".into()),
            xcode_only: true,
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("ios device build --xcode-only dry-run");
    assert!(ios_device_build.contains("--target aarch64-apple-ios"));
    assert!(ios_device_build.contains("-DCMAKE_OSX_SYSROOT=iphoneos"));
    assert!(ios_device_build.contains("-DNV_IOS_BUILD_STATIC_HOST=ON"));
    assert!(ios_device_build.contains(".xcodeproj"));
    assert!(ios_device_build.contains("team_id   A1B2C3D4E5"));
    assert!(ios_device_build.contains("skip --xcode-only"));

    let ios_device_run = run_run_command(
        AppRunOptions {
            app_path: Some(scene_dir.clone()),
            target: Some("ios".into()),
            sdk_root: Some(root.clone()),
            device: Some("My iPhone".into()),
            team: Some("A1B2C3D4E5".into()),
            pair_uri: Some("nv://pair?host=192.168.1.42&quic=8091&wss=8092&token=dev".into()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("ios device run --pair-uri dry-run");
    assert!(ios_device_run.contains("skip --pair-only"));
    assert!(ios_device_run.contains("xcodebuild -project"));
    assert!(ios_device_run.contains("-allowProvisioningUpdates"));
    assert!(ios_device_run.contains("xcrun devicectl device install app --device My iPhone"));
    assert!(ios_device_run.contains("NV_PAIR_CONNECT"));
    assert!(ios_device_run.contains("192.168.1.42"));

    // iOS-only flags rejected on non-ios targets.
    let bad_flag = run_run_command(
        AppRunOptions {
            app_path: Some(scene_dir.clone()),
            package: None,
            target: Some("macos".into()),
            shell: None,
            release: false,
            sdk_root: Some(root.clone()),
            http_port: 8090,
            direct: false,
            device: None,
            headless: true,
            pair_only: false,
            pair_uri: None,
            pair_dev: false,
            dry_run: true,
            shell_args: Vec::new(),
            ..Default::default()
        },
        &root,
    )
    .expect_err("must reject --headless on macos target");
    assert!(bad_flag.contains("only supported with --target ios-sim"), "got: {bad_flag}");

    let scene_macos = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            package: None,
            target: Some("macos".into()),
            shell: Some("macos".into()),
            kit: None,
            platforms: None,
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("app-scene macos dry-run");
    assert!(scene_macos.contains("-DNV_MODULES="));
    assert!(scene_macos.contains("button"));
    assert!(scene_macos.contains("glass"));
    assert!(scene_macos.contains("svg"));

    // Kitchen Sink collects all 11 native controls + camera automatically for ios-sim.
    let ks_ios = run_build_command(
        AppBuildOptions {
            app_path: None,
            package: Some("nativeview-example-kitchen-sink".into()),
            target: Some("ios-sim".into()),
            shell: None,
            kit: None,
            platforms: None,
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("kitchen-sink ios-sim dry-run");
    for expected_mod in [
        "button", "camera", "canvas", "checkbox", "color-picker", "date-picker", "image",
        "progress", "segmented-control", "select", "slider", "stepper", "svg", "text-input",
        "time-picker", "toggle",
    ] {
        assert!(ks_ios.contains(expected_mod), "kitchen-sink ios-sim missing module {expected_mod}: {ks_ios}");
    }

    let scene_web = run_run_command(
        AppRunOptions {
            app_path: Some(scene_dir),
            package: None,
            target: Some("web".into()),
            shell: None,
            release: true,
            sdk_root: Some(root.clone()),
            http_port: 8093,
            direct: false,
            device: None,
            headless: false,
            pair_only: false,
            pair_uri: None,
            pair_dev: false,
            dry_run: true,
            shell_args: Vec::new(),
            ..Default::default()
        },
        &root,
    )
    .map(slashes)
    .expect("app-scene web dry-run");
    assert!(scene_web.contains("--target wasm32-unknown-unknown"));
    assert!(scene_web.contains("ext  "));
    assert!(scene_web.contains("http://localhost:8093/"));
}
