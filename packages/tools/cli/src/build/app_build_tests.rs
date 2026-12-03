//! Unit tests for `nve build` / `nve run` host cache, macOS bundle IDs, and dry-run planning.

use std::fs;
use std::path::{Path, PathBuf};

use nve_cli::manifest::{ManifestAppInfo, NveManifest};

use super::host_cache::{
    cmake_configure_args, host_cache_dir, locate_cmake_shell_binary, modules_cache_key,
    reset_stale_cmake_cache, select_windows_implib, should_use_ninja_for_host, HostShell,
};
use super::macos_bundle::macos_bundle_id;
use super::pipeline::{
    desktop_shell_launch_args, resolve_target_and_shell, resolved_out_dir, run_build_command,
    run_run_command, should_direct_exec_macos, AppBuildOptions, AppRunOptions, BuildTarget,
};
use super::web_bundle::{build_web_app, copy_file_ensuring_parent};
use crate::cargo_env::{self, AppContext, NveSdkRoot};
use crate::static_http::mime_type_for;

#[test]
fn host_cache_dir_and_cmake_args_encode_modules_and_zero_recursive_cargo() {
    assert_eq!(modules_cache_key(&[]), "base");
    assert_eq!(modules_cache_key(&["blur".into(), "camera".into()]), "blur+camera");

    let cache = host_cache_dir(
        Path::new("/opt/nve/target"),
        HostShell::Macos,
        false,
        &["camera".into()],
    );
    assert_eq!(cache, PathBuf::from("/opt/nve/target/nve-hosts/macos-debug-camera"));

    let args = cmake_configure_args(
        Path::new("/opt/nve/hosts/macos-shell"),
        &cache,
        HostShell::Macos,
        false,
        &["blur".into(), "camera".into()],
        Path::new("/opt/nve/target/debug/libnve_runtime.a"),
        None,
        true,
        true,
    );
    assert!(args.contains(&"-G".to_owned()));
    assert!(args.contains(&"Ninja".to_owned()));
    assert!(args.contains(&"-DNVE_SKIP_CODEGEN=ON".to_owned()));
    assert!(args.contains(&"-DNVE_RUNTIME_PREBUILT_LIB=/opt/nve/target/debug/libnve_runtime.a".to_owned()));
    assert!(args.contains(&"-DNVE_HOST_SANITIZE=OFF".to_owned()));
    assert!(args.contains(&"-DNVE_MODULES=blur;camera".to_owned()));
    assert!(args.contains(&"-DCMAKE_C_COMPILER=/usr/bin/clang".to_owned()));
    assert!(args.contains(&"-DCMAKE_CXX_COMPILER=/usr/bin/clang++".to_owned()));

    let win_args = cmake_configure_args(
        Path::new("/opt/nve/hosts/windows-shell"),
        Path::new("/opt/nve/target/nve-hosts/windows-release-base"),
        HostShell::Windows,
        true,
        &[],
        Path::new("/opt/nve/target/release/nve_runtime.lib"),
        Some((
            Path::new("/opt/nve/target/release/nve_accessibility_windows.dll"),
            Path::new("/opt/nve/target/release/nve_accessibility_windows.dll.lib"),
        )),
        false,
        false,
    );
    assert!(win_args.contains(&"-DNVE_MODULES=".to_owned()));
    assert!(win_args.contains(&"-DNVE_A11Y_WIN_PREBUILT_DLL=/opt/nve/target/release/nve_accessibility_windows.dll".to_owned()));
    assert!(win_args.contains(&"-DNVE_A11Y_WIN_PREBUILT_IMPLIB=/opt/nve/target/release/nve_accessibility_windows.dll.lib".to_owned()));
    assert!(!win_args.iter().any(|a| a.contains("/usr/bin/clang")));
}

#[test]
fn stale_cmake_cache_detection_and_multiconfig_binary_probe() {
    let tmp = std::env::temp_dir().join(format!("nve-host-cache-test-{}", std::process::id()));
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
    fs::write(build_dir.join("Release/nve_windows_shell.exe"), b"mz").unwrap();

    assert_eq!(
        locate_cmake_shell_binary(&build_dir, "nve_windows_shell", true, ".exe"),
        Some(build_dir.join("Release/nve_windows_shell.exe"))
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
    let msvc_lib = lib_dir.join("nve_accessibility_windows.dll.lib");
    let gnu_lib = lib_dir.join("libnve_accessibility_windows.dll.a");
    fs::write(&msvc_lib, b"lib").unwrap();
    fs::write(&gnu_lib, b"a").unwrap();
    let siblings = vec![gnu_lib.clone(), msvc_lib.clone()];
    assert_eq!(select_windows_implib(&siblings, &lib_dir, true), Some(msvc_lib));
    assert_eq!(select_windows_implib(&siblings, &lib_dir, false), Some(gnu_lib));
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn target_shell_validation_bundle_ids_and_launch_args() {
    let manifest = NveManifest::parse_toml(
        r#"
[app]
name = "NVE Camera Demo"
id = "dev.nve.camera.demo"
presence = "adaptive"
width = 920
height = 860

[app.shell]
linux = "skia"
"#,
    )
    .unwrap();
    let info = ManifestAppInfo::new("nve-example-camera-demo", "0.1.0", "nve_camera_demo");

    assert_eq!(macos_bundle_id(&manifest, &info, HostShell::Macos), "dev.nve.camera.demo");
    assert_eq!(macos_bundle_id(&manifest, &info, HostShell::Skia), "dev.nve.camera.demo.skia");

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
        Path::new("/opt/nve/target"),
        "nve_camera_demo",
        BuildTarget::Macos,
        Some(HostShell::Skia),
        None,
        Path::new("/opt/nve"),
    );
    assert_eq!(out, PathBuf::from("/opt/nve/target/nve-apps/nve_camera_demo/macos-skia"));
    assert!(should_direct_exec_macos(true, &[]));
    assert!(should_direct_exec_macos(false, &["--screenshot".into(), "out.png".into()]));
    assert!(should_direct_exec_macos(false, &["--help".into()]));
    assert!(!should_direct_exec_macos(false, &["--width".into(), "800".into()]));
    assert_eq!(mime_type_for(Path::new("manifest.json")), "application/json; charset=utf-8");
    assert_eq!(mime_type_for(Path::new("app.webmanifest")), "application/json; charset=utf-8");

    let args = desktop_shell_launch_args(
        HostShell::Skia,
        Path::new("/out/libnve_camera_demo.so"),
        &manifest,
        &["--backend".into(), "cpu".into()],
    );
    assert_eq!(
        args,
        vec![
            "--dylib",
            "/out/libnve_camera_demo.so",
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
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
        },
        &root,
    )
    .expect("camera macos dry-run");
    assert!(cam_macos.contains("modules:  camera"));
    assert!(cam_macos.contains("-DNVE_MODULES=camera"));
    assert!(cam_macos.contains("dev.nve.camera.demo"));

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
            dry_run: true,
            shell_args: Vec::new(),
        },
        &root,
    )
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
            dry_run: true,
            shell_args: vec!["--screenshot".into(), "out.png".into()],
        },
        &root,
    )
    .expect("camera macos screenshot direct dry-run");
    assert!(cam_macos_direct.contains("Contents/MacOS/NveCameraDemo --screenshot out.png"));
    assert!(!cam_macos_direct.contains("open -W -n"));

    let scene_macos = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            package: None,
            target: Some("macos".into()),
            shell: Some("macos".into()),
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
        },
        &root,
    )
    .expect("app-scene macos dry-run");
    assert!(scene_macos.contains("modules:  base"));
    assert!(scene_macos.contains("-DNVE_MODULES="));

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
            dry_run: true,
            shell_args: Vec::new(),
        },
        &root,
    )
    .expect("app-scene web dry-run");
    assert!(scene_web.contains("--target wasm32-unknown-unknown"));
    assert!(scene_web.contains("ext  "));
    assert!(scene_web.contains("http://localhost:8093/"));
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
        has_web_feature: false,
        has_lockfile: false,
        host_modules: Vec::new(),
    };
    let err = build_web_app(
        &app,
        &NveSdkRoot(PathBuf::from("/opt/nve")),
        &NveManifest::default(),
        Path::new("/tmp/out"),
        false,
    )
    .expect_err("must reject package without [features] web");
    assert!(err.contains("web"), "got: {err}");

    let missing_err =
        copy_file_ensuring_parent(Path::new("/tmp/nve-does-not-exist-xyz"), Path::new("/tmp/dst"))
            .expect_err("must reject missing web asset");
    assert!(missing_err.contains("required asset not found"), "got: {missing_err}");
}
