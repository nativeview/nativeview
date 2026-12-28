//! Android dry-run plan, signing filename/task parity, and pair-only helper tests.

use std::path::{Path, PathBuf};

use nativeview_cli::manifest::AndroidArtifactFormat;

use super::bundle::{android_apk_output_path_for_signing, android_compose_gradle_task};
use super::run::{
    android_am_start_args, extract_pair_token, extract_pair_ws_port, posix_shell_quote,
};
use crate::build::pipeline::{run_build_command, run_run_command, AppBuildOptions, AppRunOptions};
use crate::build::signing::android::{AndroidReleaseSigning, ResolvedAndroidSigning};
use crate::build::signing::SecretValue;
use crate::build::SigningCliArgs;
use crate::cargo_env;

#[test]
fn android_pair_only_plans_and_adb_reverse_am_start_helpers() {
    assert_eq!(
        extract_pair_ws_port(
            "nv://pair?host=127.0.0.1&quic=8091&wss=8092&token=secret123&w=393&h=852"
        ),
        Some(8092)
    );
    assert_eq!(extract_pair_ws_port("nv://pair?host=127.0.0.1:9443&token=t"), Some(9443));
    assert_eq!(
        extract_pair_ws_port("nv://pair?endpoint=ws://127.0.0.1:8765/nativeview-wire&token=t"),
        Some(8765)
    );
    assert_eq!(extract_pair_ws_port("wss://[::1]:8099/nativeview-wire"), Some(8099));
    assert_eq!(extract_pair_ws_port("nv://pair?host=127.0.0.1"), None);

    assert_eq!(
        extract_pair_token("nv://pair?host=127.0.0.1&wss=8092&token=nv_tok_42&w=393"),
        Some("nv_tok_42".to_owned())
    );
    assert_eq!(extract_pair_token("ws://127.0.0.1:8092"), None);
    assert_eq!(posix_shell_quote("a&b'c"), "'a&b'\\''c'");

    let pair_uri = "nv://pair?host=127.0.0.1&quic=8091&wss=8092&token=tok_xyz";
    let am_args = android_am_start_args(
        "emulator-5554",
        "io.github.nativeview.demo/io.github.nativeview.android.NvMainActivity",
        Some(pair_uri),
        None,
    );
    assert!(am_args.contains(&"--es".to_owned()));
    assert!(am_args.contains(&"pair_connect".to_owned()));
    assert!(am_args.contains(&format!("'{pair_uri}'")));
    assert!(am_args.contains(&"pair_token".to_owned()));
    assert!(am_args.contains(&"'tok_xyz'".to_owned()));

    let root = cargo_env::find_workspace_root();
    let scene_dir = root.join("packages/modules/app-scene/example");

    let pair_build = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            target: Some("android".into()),
            shell: Some("view".into()),
            sdk_root: Some(root.clone()),
            pair_only: true,
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("android --pair-only build dry-run");
    assert!(pair_build.contains("skip --pair-only (no embedded Android app cdylib)"));
    assert!(!pair_build.contains("libnv_app.so"));

    let pair_run = run_run_command(
        AppRunOptions {
            app_path: Some(scene_dir),
            target: Some("android".into()),
            shell: Some("compose".into()),
            sdk_root: Some(root.clone()),
            device: Some("emulator-5554".into()),
            pair_uri: Some(pair_uri.to_owned()),
            dry_run: true,
            ..Default::default()
        },
        &root,
    )
    .expect("android --pair-uri run dry-run");
    assert!(pair_run.contains("skip --pair-only (no embedded Android app cdylib)"));
    assert!(!pair_run.contains("libnv_app.so"));
    assert!(pair_run.contains("adb -s emulator-5554 reverse tcp:8092 tcp:8092"));
    assert!(pair_run.contains("--es pair_connect"));
    assert!(pair_run.contains("--es pair_token 'tok_xyz'"));
}

#[test]
fn android_signing_output_names_and_dry_run_plans_stay_in_parity_across_view_and_compose() {
    let out = Path::new("/out");
    let dbg = ResolvedAndroidSigning::Debug { keystore: PathBuf::from("/tmp/debug.keystore") };
    let dis = ResolvedAndroidSigning::Disabled;
    let rel = ResolvedAndroidSigning::Release(AndroidReleaseSigning {
        keystore: PathBuf::from("/tmp/release.jks"),
        key_alias: "app".into(),
        store_password: SecretValue::new("NV_SIGN_ANDROID_STORE_PASS", "secret"),
        key_password: SecretValue::new("NV_SIGN_ANDROID_KEY_PASS", "secret"),
        format: AndroidArtifactFormat::Apk,
        v1_signing: Some(false),
        v2_signing: Some(true),
        v3_signing: Some(true),
        v4_signing: Some(false),
    });

    assert_eq!(android_apk_output_path_for_signing(out, "demo", false, &dbg), PathBuf::from("/out/demo-debug.apk"));
    assert_eq!(android_apk_output_path_for_signing(out, "demo", true, &dbg), PathBuf::from("/out/demo-debug.apk"));
    assert_eq!(android_apk_output_path_for_signing(out, "demo", false, &dis), PathBuf::from("/out/demo-debug-unsigned.apk"));
    assert_eq!(android_apk_output_path_for_signing(out, "demo", true, &dis), PathBuf::from("/out/demo-release-unsigned.apk"));
    assert_eq!(android_apk_output_path_for_signing(out, "demo", true, &rel), PathBuf::from("/out/demo-release.apk"));
    assert_eq!(android_compose_gradle_task(true, &dbg), ("assembleDebug", "debug"));
    assert_eq!(android_compose_gradle_task(true, &dis), ("assembleRelease", "release"));
    assert_eq!(android_compose_gradle_task(false, &dis), ("assembleDebug", "debug"));
    assert_eq!(android_compose_gradle_task(true, &rel), ("assembleRelease", "release"));

    let root = cargo_env::find_workspace_root();
    let scene_dir = root.join("packages/modules/app-scene/example");

    let view_adhoc = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            target: Some("android".into()),
            shell: Some("view".into()),
            release: true,
            sdk_root: Some(root.clone()),
            dry_run: true,
            signing: SigningCliArgs { sign_mode: Some("adhoc".into()), ..Default::default() },
            ..Default::default()
        },
        &root,
    )
    .expect("android view --release --sign-mode adhoc dry-run");
    assert!(view_adhoc.contains("nativeview_app_scene_demo-debug.apk"), "{view_adhoc}");

    let view_disabled = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            target: Some("android".into()),
            shell: Some("view".into()),
            release: true,
            sdk_root: Some(root.clone()),
            dry_run: true,
            signing: SigningCliArgs { sign_mode: Some("disabled".into()), ..Default::default() },
            ..Default::default()
        },
        &root,
    )
    .expect("android view --release --sign-mode disabled dry-run");
    assert!(view_disabled.contains("nativeview_app_scene_demo-release-unsigned.apk"), "{view_disabled}");

    let compose_adhoc = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir),
            target: Some("android".into()),
            shell: Some("compose".into()),
            release: true,
            sdk_root: Some(root.clone()),
            dry_run: true,
            signing: SigningCliArgs { sign_mode: Some("adhoc".into()), ..Default::default() },
            ..Default::default()
        },
        &root,
    )
    .expect("android compose --release --sign-mode adhoc dry-run");
    assert!(compose_adhoc.contains("assembleDebug --no-daemon"), "{compose_adhoc}");
    assert!(compose_adhoc.contains("nativeview_app_scene_demo-debug.apk"), "{compose_adhoc}");
}
