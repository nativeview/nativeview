use std::path::Path;

use nativeview_cli::manifest::NvManifest;

use super::host_cache::{cargo_host_shell_spec, host_cache_dir, HostShell};
use super::pipeline::{
    resolve_target_and_shell_with_linux_default, resolved_out_dir, run_build_command,
    run_run_command, AppBuildOptions, AppRunOptions, BuildTarget,
};
use super::options::desktop_shell_launch_args;
use super::signing::SigningCliArgs;
use crate::cargo_env::{self, ArtifactKind, BuildProfile};

#[test]
fn host_shell_tui_parses_resolves_package_and_cache_key() {
    assert_eq!(HostShell::parse("tui").unwrap(), HostShell::Tui);
    assert_eq!(HostShell::parse(" TUI ").unwrap(), HostShell::Tui);
    assert_eq!(HostShell::Tui.as_str(), "tui");
    assert_eq!(HostShell::Tui.cmake_host_dir(), None);
    assert_eq!(HostShell::Tui.cmake_target_name(), None);
    assert_eq!(
        HostShell::Tui.cargo_shell_package(),
        Some("nativeview-tui-shell")
    );
    assert_eq!(
        HostShell::Skia.cargo_shell_package(),
        Some("nativeview-skia-shell")
    );
    assert_eq!(HostShell::Macos.cargo_shell_package(), None);

    let err = HostShell::parse("bogus").unwrap_err();
    assert!(err.contains("tui"), "error should list tui: {err}");

    let cache = host_cache_dir(
        Path::new("/tmp/target"),
        HostShell::Tui,
        BuildProfile::Debug,
        true,
        false,
        &[],
    );
    assert_eq!(cache, Path::new("/tmp/target/nv-hosts/tui-debug-base"));
    let cache_rel = host_cache_dir(
        Path::new("/tmp/target"),
        HostShell::Tui,
        BuildProfile::Release,
        true,
        false,
        &["camera".into()],
    );
    assert_eq!(cache_rel, Path::new("/tmp/target/nv-hosts/tui-release-camera"));

    let root = cargo_env::find_workspace_root();
    let spec = cargo_host_shell_spec(&root, &root.join("target"), HostShell::Tui, BuildProfile::Release)
        .expect("tui cargo shell spec");
    assert_eq!(spec.package, "nativeview-tui-shell");
    assert_eq!(spec.artifact_name, "nativeview-tui-shell");
    assert_eq!(spec.kind, ArtifactKind::Bin);
    assert_eq!(spec.profile, BuildProfile::Release);
    assert!(spec.cargo_args().contains(&"nativeview-tui-shell".to_owned()));
}

#[test]
fn tui_shell_resolves_across_macos_linux_windows_and_omits_gui_manifest_args() {
    let manifest = NvManifest::parse_toml(
        r#"
        [app]
        name = "TermDemo"
        presence = "adaptive"
        width = 1280
        height = 800
        [app.shell]
        macos = "tui"
        linux = "tui"
        windows = "tui"
        "#,
    )
    .expect("manifest with tui shell");

    for (target_name, expected_target) in [
        ("macos", BuildTarget::Macos),
        ("linux", BuildTarget::Linux),
        ("windows", BuildTarget::Windows),
    ] {
        assert_eq!(
            resolve_target_and_shell_with_linux_default(
                Some(target_name),
                None,
                &manifest,
                || HostShell::Gtk
            )
            .unwrap(),
            (expected_target, Some(HostShell::Tui))
        );
        assert_eq!(
            resolve_target_and_shell_with_linux_default(
                Some(target_name),
                Some("tui"),
                &NvManifest::default(),
                || HostShell::Gtk
            )
            .unwrap(),
            (expected_target, Some(HostShell::Tui))
        );
    }

    assert!(
        resolve_target_and_shell_with_linux_default(
            Some("android"),
            Some("tui"),
            &NvManifest::default(),
            || HostShell::Gtk
        )
        .is_err()
    );

    let out = resolved_out_dir(
        Path::new("/repo/target"),
        "demo",
        BuildTarget::Macos,
        Some(HostShell::Tui),
        None,
        Path::new("/repo"),
    );
    assert_eq!(out, Path::new("/repo/target/nv-apps/demo/macos-tui"));

    // TUI launch args must omit `--presence` and pixel `--width`/`--height`, pass `--no-ws`, and forward user args.
    let args = desktop_shell_launch_args(
        HostShell::Tui,
        Some(Path::new("/tmp/libdemo.dylib")),
        &manifest,
        &["--width".into(), "100".into(), "--screenshot".into(), "out.txt".into()],
    );
    assert_eq!(
        args,
        vec![
            "--dylib",
            "/tmp/libdemo.dylib",
            "--no-ws",
            "--width",
            "100",
            "--screenshot",
            "out.txt",
        ]
    );
}

#[test]
fn build_and_run_dry_run_plans_stage_tui_binary_without_macos_app_bundle() {
    let root = cargo_env::find_workspace_root();
    let app_dir = root.join("packages/modules/camera/example");

    let build_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir.clone()),
            target: Some("macos".into()),
            shell: Some("tui".into()),
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..AppBuildOptions::default()
        },
        &root,
    )
    .expect("macos tui dry-run build plan");
    assert!(build_plan.contains("target:   macos (shell=tui)"), "{build_plan}");
    assert!(
        build_plan.contains("cargo build")
            && build_plan.contains("-p nativeview-tui-shell --bin nativeview-tui-shell"),
        "{build_plan}"
    );
    assert!(build_plan.contains("[3/3] Stage desktop bundle"), "{build_plan}");
    assert!(!build_plan.contains("macOS .app bundle"), "{build_plan}");

    let run_plan = run_run_command(
        AppRunOptions {
            app_path: Some(app_dir),
            target: Some("macos".into()),
            shell: Some("tui".into()),
            sdk_root: Some(root.clone()),
            dry_run: true,
            shell_args: vec!["--screenshot".into(), "-".into()],
            ..AppRunOptions::default()
        },
        &root,
    )
    .expect("macos tui dry-run run plan");
    assert!(run_plan.contains("nativeview-tui-shell"), "{run_plan}");
    assert!(run_plan.contains("--no-ws --screenshot -"), "{run_plan}");
    assert!(!run_plan.contains("--presence"), "{run_plan}");
    assert!(!run_plan.contains("--width 920"), "{run_plan}");
}

#[test]
fn windows_tui_dry_run_skips_msix_manifest_and_macos_tui_handles_or_rejects_signing() {
    let root = cargo_env::find_workspace_root();
    let app_dir = root.join("packages/modules/camera/example");

    // Windows `--shell tui` must NOT emit MSIX `Package.appxmanifest` or splash PNGs.
    let win_tui = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir.clone()),
            target: Some("windows".into()),
            shell: Some("tui".into()),
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..AppBuildOptions::default()
        },
        &root,
    )
    .expect("windows tui dry-run plan");
    assert!(win_tui.contains("target:   windows (shell=tui)"), "{win_tui}");
    assert!(win_tui.contains("nativeview-tui-shell.exe"), "{win_tui}");
    assert!(
        !win_tui.contains("Package.appxmanifest") && !win_tui.contains("msix"),
        "windows --shell tui must skip MSIX manifest staging: {win_tui}"
    );

    // Windows GUI shell (`skia`) still emits MSIX manifest.
    let win_gui = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir.clone()),
            target: Some("windows".into()),
            shell: Some("skia".into()),
            sdk_root: Some(root.clone()),
            dry_run: true,
            ..AppBuildOptions::default()
        },
        &root,
    )
    .expect("windows skia dry-run plan");
    assert!(win_gui.contains("Package.appxmanifest"), "{win_gui}");

    // macOS `--shell tui` with explicit `--sign-identity` emits `codesign` for staged binaries.
    let mac_signed = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir.clone()),
            target: Some("macos".into()),
            shell: Some("tui".into()),
            sdk_root: Some(root.clone()),
            dry_run: true,
            signing: SigningCliArgs {
                sign_identity: Some("Developer ID Application: Test Org".into()),
                ..SigningCliArgs::default()
            },
            ..AppBuildOptions::default()
        },
        &root,
    )
    .expect("macos tui signed dry-run plan");
    assert!(
        mac_signed.contains("codesign --force --sign Developer ID Application: Test Org"),
        "expected codesign plan for staged macOS TUI binaries: {mac_signed}"
    );
    assert!(mac_signed.contains("codesign --verify --strict"), "{mac_signed}");

    // macOS `--shell tui` with `--sign-mode release` and no identity must fail closed.
    let release_err = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir.clone()),
            target: Some("macos".into()),
            shell: Some("tui".into()),
            sdk_root: Some(root.clone()),
            dry_run: true,
            signing: SigningCliArgs {
                sign_mode: Some("release".into()),
                ..SigningCliArgs::default()
            },
            ..AppBuildOptions::default()
        },
        &root,
    )
    .expect_err("macos --shell tui --sign-mode release without identity must fail closed");
    assert!(release_err.contains("signing identity"), "got: {release_err}");

    // macOS `--shell tui` with `--notarize` or `--provisioning-profile` must reject explicitly.
    let notarize_err = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir.clone()),
            target: Some("macos".into()),
            shell: Some("tui".into()),
            sdk_root: Some(root.clone()),
            dry_run: true,
            signing: SigningCliArgs {
                sign_identity: Some("Developer ID Application: Test Org".into()),
                notarize: true,
                ..SigningCliArgs::default()
            },
            ..AppBuildOptions::default()
        },
        &root,
    )
    .expect_err("--notarize with --shell tui must be rejected");
    assert!(notarize_err.contains("notarization") && notarize_err.contains("--shell tui"), "got: {notarize_err}");

    let profile_err = run_build_command(
        AppBuildOptions {
            app_path: Some(app_dir),
            target: Some("macos".into()),
            shell: Some("tui".into()),
            sdk_root: Some(root.clone()),
            dry_run: true,
            signing: SigningCliArgs {
                provisioning_profile: Some(root.join("dummy.provisionprofile")),
                ..SigningCliArgs::default()
            },
            ..AppBuildOptions::default()
        },
        &root,
    )
    .expect_err("--provisioning-profile with --shell tui must be rejected");
    assert!(
        profile_err.contains("provisioning profile") && profile_err.contains("--shell tui"),
        "got: {profile_err}"
    );
}
