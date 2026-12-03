//! Unit tests for Android SDK/NDK/JDK discovery, OpenJ9->HotSpot/Gradle switching, Compose Gradle
//! synthesis, and `view` vs `compose` dry-run build/run plans.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use nve_cli::manifest::{AndroidShell, ManifestAppInfo, NveManifest};

use super::android_bundle::{android_apk_output_path, android_launch_component};
use super::android_compose::{
    render_compose_build_gradle, render_compose_main_activity, render_compose_settings_gradle,
    synthesize_compose_project,
};
use super::android_tools::{
    compare_version_names, detect_android_sdk_root_from, parse_java_version_output, select_jdk,
    JavaVersionInfo, JdkProbe, JdkRequirement,
};
use super::host_cache::HostShell;
use super::pipeline::{
    resolve_target_and_shell, run_build_command, run_run_command, AppBuildOptions, AppRunOptions,
    BuildTarget,
};
use crate::cargo_env;

#[test]
fn parses_java_version_output_and_switches_off_openj9_and_jdk25() {
    let openj9_25 = parse_java_version_output(
        "openjdk version \"25.0.3\" 2026-04-21\n\
         Eclipse OpenJ9 VM Homebrew (build 25.0.3-openj9-0.59.0)\n",
    );
    assert_eq!(openj9_25, JavaVersionInfo { is_openj9: true, major: Some(25) });

    let temurin_21 = parse_java_version_output(
        "openjdk version \"21.0.11\" 2026-04-21 LTS\n\
         OpenJDK 64-Bit Server VM Temurin-21.0.11+10\n",
    );
    assert_eq!(temurin_21, JavaVersionInfo { is_openj9: false, major: Some(21) });

    let legacy_8 = parse_java_version_output("java version \"1.8.0_392\"\nJava HotSpot(TM) 64-Bit");
    assert_eq!(legacy_8, JavaVersionInfo { is_openj9: false, major: Some(8) });

    let probe_openj9 = JdkProbe {
        java_home: Some(PathBuf::from("/opt/openj9")),
        info: openj9_25,
        has_javac_and_keytool: true,
    };
    let probe_hotspot_25 = JdkProbe {
        java_home: Some(PathBuf::from("/opt/jdk25")),
        info: JavaVersionInfo { is_openj9: false, major: Some(25) },
        has_javac_and_keytool: true,
    };
    let probe_hotspot_17 = JdkProbe {
        java_home: Some(PathBuf::from("/opt/temurin17")),
        info: JavaVersionInfo { is_openj9: false, major: Some(17) },
        has_javac_and_keytool: true,
    };
    let probe_hotspot_21 = JdkProbe {
        java_home: Some(PathBuf::from("/opt/temurin21")),
        info: temurin_21,
        has_javac_and_keytool: true,
    };

    // OpenJ9 default -> switches to HotSpot for `d8` (`HotSpotAny`).
    let picked_view = select_jdk(
        Some(&probe_openj9),
        &[probe_openj9.clone(), probe_hotspot_25.clone(), probe_hotspot_21.clone()],
        JdkRequirement::HotSpotAny,
    )
    .expect("must switch off OpenJ9");
    assert!(picked_view.switched);
    assert_eq!(picked_view.java_home.as_deref(), Some(Path::new("/opt/jdk25")));

    // JDK 25 HotSpot default -> rejected for Gradle 8.11.1 (`HotSpotGradle`), prefers JDK 21 over 17.
    let picked_gradle = select_jdk(
        Some(&probe_hotspot_25),
        &[probe_hotspot_25.clone(), probe_hotspot_17.clone(), probe_hotspot_21.clone()],
        JdkRequirement::HotSpotGradle,
    )
    .expect("must pick JDK 21 for Gradle");
    assert!(picked_gradle.switched);
    assert_eq!(picked_gradle.java_home.as_deref(), Some(Path::new("/opt/temurin21")));

    // Default already HotSpot JDK 21 -> stays without switching.
    let kept = select_jdk(Some(&probe_hotspot_21), &[], JdkRequirement::HotSpotGradle).unwrap();
    assert!(!kept.switched);

    // No HotSpot JDK installed -> actionable error mentioning OpenJ9.
    let err_view = select_jdk(
        Some(&probe_openj9),
        std::slice::from_ref(&probe_openj9),
        JdkRequirement::HotSpotAny,
    )
        .expect_err("must fail when only OpenJ9 is available");
    assert!(err_view.contains("OpenJ9"), "got: {err_view}");

    // Only JDK 25 available -> actionable error mentioning Gradle 8.11.1.
    let err_gradle = select_jdk(
        Some(&probe_hotspot_25),
        std::slice::from_ref(&probe_hotspot_25),
        JdkRequirement::HotSpotGradle,
    )
    .expect_err("must reject JDK 25 for Gradle");
    assert!(err_gradle.contains("Gradle 8.11.1"), "got: {err_gradle}");
}

#[test]
fn version_sorting_and_sdk_root_precedence() {
    assert_eq!(compare_version_names("28.2.13676358", "27.1.12297006"), Ordering::Greater);
    assert_eq!(compare_version_names("android-36.1", "android-36"), Ordering::Greater);
    assert_eq!(compare_version_names("android-35", "android-9"), Ordering::Greater);

    let tmp = std::env::temp_dir().join(format!("nve-android-sdk-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let sdk_a = tmp.join("sdk-a");
    let sdk_b = tmp.join("sdk-b");
    fs::create_dir_all(&sdk_a).unwrap();
    fs::create_dir_all(&sdk_b).unwrap();
    assert_eq!(
        detect_android_sdk_root_from(Some(&sdk_a), Some(&sdk_b), None).unwrap(),
        sdk_a
    );
    assert_eq!(
        detect_android_sdk_root_from(None, Some(&sdk_b), None).unwrap(),
        sdk_b
    );
    assert!(detect_android_sdk_root_from(None, None, Some(&tmp)).is_err());
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn synthesizes_compose_gradle_projects_for_base_and_camera_apps() {
    let sdk = Path::new("/opt/nve-sdk");
    let android_sdk = Path::new("/opt/android-sdk");

    let base_manifest = NveManifest::parse_toml(
        r#"
[app]
name = "NVE App Scene Demo"
id = "dev.nve.appscene.demo"
multi_scene = true
pip = true

[app.shell]
android = "compose"
"#,
    )
    .unwrap();
    let base_info = ManifestAppInfo::new("nve-example-app-scene-demo", "0.1.0", "nve_app_scene_demo");

    let base_settings = render_compose_settings_gradle(sdk, &base_info.lib_name, false);
    assert!(base_settings.contains("includeBuild(\"/opt/nve-sdk/hosts/compose-kit\")"));
    assert!(!base_settings.contains("dev.nve:camera"));

    let base_gradle = render_compose_build_gradle(&base_manifest, &base_info, false);
    assert!(base_gradle.contains("id(\"com.android.application\") version \"8.8.2\""));
    assert!(base_gradle.contains("id(\"org.jetbrains.kotlin.android\") version \"2.1.10\""));
    assert!(base_gradle.contains("applicationId = \"dev.nve.appscene.demo\""));
    assert!(base_gradle.contains("implementation(\"dev.nve:compose-kit\")"));
    assert!(!base_gradle.contains("implementation(\"dev.nve:camera\")"));

    let base_kt = render_compose_main_activity("dev.nve.appscene.demo", false);
    assert!(base_kt.contains("class MainActivity : NveHostActivity()"));
    assert!(base_kt.contains("libnve_app.so"));
    assert!(base_kt.contains("EXTRA_NVE_SURFACE_KEY"));
    assert!(base_kt.contains("EXTRA_NVE_SURFACE_TITLE"));
    assert!(base_kt.contains("controller?.setProps"));
    assert!(!base_kt.contains("CameraHostBridge"));

    let cam_manifest = NveManifest::parse_toml(
        r#"
[app]
name = "NVE Camera Demo"
id = "dev.nve.camera.demo"

[app.shell]
android = "compose"

[android]
min_sdk = 26
target_sdk = 35
permissions = ["android.permission.CAMERA", "android.permission.RECORD_AUDIO"]
"#,
    )
    .unwrap();
    let cam_info = ManifestAppInfo::new("nve-example-camera-demo", "0.1.0", "nve_camera_demo");

    let tmp = std::env::temp_dir().join(format!("nve-compose-synth-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let proj = synthesize_compose_project(
        &tmp,
        sdk,
        android_sdk,
        &cam_manifest,
        &cam_info,
        &["camera".to_owned()],
    )
    .expect("synthesize camera compose project");

    let settings = fs::read_to_string(&proj.settings_gradle).unwrap();
    assert!(settings.contains("packages/modules/camera/android"));
    assert!(settings.contains("dev.nve:camera"));

    let gradle = fs::read_to_string(&proj.build_gradle).unwrap();
    assert!(gradle.contains("minSdk = 26"));
    assert!(gradle.contains("implementation(\"dev.nve:camera\")"));

    let kt = fs::read_to_string(&proj.main_activity_kt).unwrap();
    assert!(kt.contains("package dev.nve.camera.demo"));
    assert!(kt.contains("AndroidCameraHost"));
    assert!(kt.contains("CameraHostBridge.register("));
    assert!(kt.contains("ActivityCameraDelegate"));

    let xml = fs::read_to_string(&proj.manifest_xml).unwrap();
    assert!(xml.contains("android.permission.CAMERA"));
    assert!(xml.contains("android.permission.RECORD_AUDIO"));
    assert!(xml.contains("android:name=\".MainActivity\""));
    assert!(proj.jni_arm64_dir.is_dir());

    // Changing app id cleans stale MainActivity.kt from previous package path.
    let old_kt = proj.main_activity_kt.clone();
    let renamed = NveManifest::parse_toml("[app]\nid = \"dev.nve.camera.v2\"\n").unwrap();
    let proj2 = synthesize_compose_project(&tmp, sdk, android_sdk, &renamed, &cam_info, &[]).unwrap();
    assert!(!old_kt.exists(), "stale MainActivity.kt must be removed");
    assert!(proj2.main_activity_kt.is_file());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn android_shell_resolution_and_dry_run_plans_cover_view_and_compose() {
    let default_manifest = NveManifest::default();
    assert_eq!(
        resolve_target_and_shell(Some("android"), None, &default_manifest).unwrap(),
        (BuildTarget::Android, Some(HostShell::View))
    );
    assert_eq!(
        resolve_target_and_shell(Some("android"), Some("compose"), &default_manifest).unwrap(),
        (BuildTarget::Android, Some(HostShell::Compose))
    );
    assert!(resolve_target_and_shell(Some("android"), Some("macos"), &default_manifest).is_err());
    assert!(resolve_target_and_shell(Some("macos"), Some("compose"), &default_manifest).is_err());

    assert_eq!(
        android_launch_component("dev.nve.demo", AndroidShell::View),
        "dev.nve.demo/dev.nve.android.NveMainActivity"
    );
    assert_eq!(
        android_launch_component("dev.nve.demo", AndroidShell::Compose),
        "dev.nve.demo/.MainActivity"
    );
    assert_eq!(
        android_apk_output_path(Path::new("/out"), "nve_demo", false),
        PathBuf::from("/out/nve_demo-debug.apk")
    );
    assert_eq!(
        android_apk_output_path(Path::new("/out"), "nve_demo", true),
        PathBuf::from("/out/nve_demo-release.apk")
    );

    let root = cargo_env::find_workspace_root();
    let scene_dir = root.join("packages/modules/app-scene/example");
    let cam_dir = root.join("packages/modules/camera/example");

    let view_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir.clone()),
            package: None,
            target: Some("android".into()),
            shell: Some("view".into()),
            release: false,
            out: None,
            sdk_root: Some(root.clone()),
            dry_run: true,
        },
        &root,
    )
    .expect("android view dry-run");
    assert!(view_plan.contains("target:   android (shell=view)"));
    assert!(view_plan.contains("--target aarch64-linux-android"));
    assert!(view_plan.contains("javac --release 11"));
    assert!(view_plan.contains("d8 --min-api 24"));
    assert!(view_plan.contains("aapt2 link"));
    assert!(view_plan.contains("nve_app_scene_demo-debug.apk"));

    let compose_run = run_run_command(
        AppRunOptions {
            app_path: Some(cam_dir),
            package: None,
            target: Some("android".into()),
            shell: Some("compose".into()),
            release: true,
            sdk_root: Some(root.clone()),
            http_port: 8090,
            direct: false,
            device: Some("emulator-5554".into()),
            headless: false,
            pair_only: false,
            pair_uri: None,
            pair_dev: false,
            dry_run: true,
            shell_args: Vec::new(),
        },
        &root,
    )
    .expect("android compose run dry-run");
    assert!(compose_run.contains("target:   android (shell=compose)"));
    assert!(compose_run.contains("dev.nve:compose-kit, dev.nve:camera"));
    assert!(compose_run.contains("-PnveSkipCodegen assembleRelease"));
    assert!(compose_run.contains("nve_camera_demo-release.apk"));
    assert!(compose_run.contains("adb -s emulator-5554 install -r"));
    assert!(compose_run.contains("adb -s emulator-5554 shell am start -W -n dev.nve.camera.demo/.MainActivity"));
}
