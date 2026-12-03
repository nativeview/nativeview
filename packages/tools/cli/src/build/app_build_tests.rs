//! Unit tests for `nve build` / `nve run` host cache, macOS bundle IDs, and dry-run planning.

use std::fs;
use std::path::{Path, PathBuf};

use nve_cli::manifest::{ManifestAppInfo, NveManifest};

use super::host_cache::{
    cmake_configure_args, host_cache_dir, locate_cmake_shell_binary, modules_cache_key,
    reset_stale_cmake_cache, HostShell,
};
use super::macos_bundle::macos_bundle_id;
use super::pipeline::{
    desktop_shell_launch_args, resolve_target_and_shell, resolved_out_dir, run_build_command,
    run_run_command, AppBuildOptions, AppRunOptions, BuildTarget,
};
use crate::cargo_env;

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
        format!("CMAKE_HOME_DIRECTORY:INTERNAL={}\n", src_a.display()),
    )
    .unwrap();
    fs::write(build_dir.join("Release/nve_windows_shell.exe"), b"mz").unwrap();

    assert_eq!(
        locate_cmake_shell_binary(&build_dir, "nve_windows_shell", true, ".exe"),
        Some(build_dir.join("Release/nve_windows_shell.exe"))
    );
    assert!(!reset_stale_cmake_cache(&build_dir, &src_a).unwrap());
    assert!(build_dir.exists());
    assert!(reset_stale_cmake_cache(&build_dir, &src_b).unwrap());
    assert!(!build_dir.exists());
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
    )
    .unwrap();
    assert_eq!(out, PathBuf::from("/opt/nve/target/nve-apps/nve_camera_demo/macos-skia"));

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
            dry_run: true,
            shell_args: Vec::new(),
        },
        &root,
    )
    .expect("camera linux dry-run");
    assert!(cam_linux.contains("shell=skia"));
    assert!(cam_linux.contains("--width 920 --height 860 --no-ws"));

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
