//! Unit tests for Android SDK/NDK/JDK discovery, OpenJ9->HotSpot/Gradle switching, Compose Gradle
//! synthesis, pure-Rust APK ZIP appending, `adb` parsing, and `view` vs `compose` dry-run plans.

use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AndroidShell, ManifestAppInfo, NvManifest};

use super::bundle::{
    android_apk_output_path, android_cmake_configure_args, android_shell_cache_dir,
    copy_if_changed, find_gradle_apk, ANDROID_JNI_CMAKE_DIR,
};
use super::compose::{
    escape_properties_path, render_compose_build_gradle, render_compose_main_activity,
    parse_pack_include_builds, render_compose_settings_gradle, standard_android_pack_builds, synthesize_compose_project,
};
use super::run::{
    android_am_start_args, android_launch_component, extract_pair_token, extract_pair_ws_port,
    parse_adb_devices_output, posix_shell_quote, validate_am_start_output,
};
use super::tools::{
    compare_version_names, detect_android_sdk_root_from, find_bundled_sdk_ninja, jdk_tool,
    locate_ndk_clang_in, parse_java_version_output, select_jdk, JavaVersionInfo, JdkProbe,
    JdkRequirement, NinjaLocation, SelectedJdk,
};
use super::view::append_stored_entries_to_zip;
use crate::build::host_cache::HostShell;
use crate::build::pipeline::{
    resolve_target_and_shell, run_build_command, run_run_command, AppBuildOptions, AppRunOptions,
    BuildTarget,
};
use crate::cargo_env;

#[test]
fn parses_java_version_output_and_switches_off_openj9_jdk8_jre_and_jdk25() {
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
    let probe_jdk8 = JdkProbe {
        java_home: Some(PathBuf::from("/opt/jdk8")),
        info: legacy_8,
        has_javac_and_keytool: true,
    };
    let probe_jre21 = JdkProbe {
        java_home: Some(PathBuf::from("/opt/jre21")),
        info: temurin_21.clone(),
        has_javac_and_keytool: false,
    };
    let probe_jdk11 = JdkProbe {
        java_home: Some(PathBuf::from("/opt/jdk11")),
        info: JavaVersionInfo { is_openj9: false, major: Some(11) },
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

    // OpenJ9 default -> switches to HotSpot >= 17 over 11 (`HotSpotAny`) and rejects JDK 8 & JRE-only.
    let picked_view = select_jdk(
        Some(&probe_openj9),
        &[probe_jdk8.clone(), probe_jre21.clone(), probe_jdk11.clone(), probe_hotspot_17.clone()],
        JdkRequirement::HotSpotAny,
    )
    .expect("must pick HotSpot JDK 17 over JDK 11/8/JRE");
    assert!(picked_view.switched);
    assert_eq!(picked_view.java_home.as_deref(), Some(Path::new("/opt/temurin17")));

    // JDK 8 alone is rejected for `HotSpotAny` (`javac --release 11` needs JDK 11+).
    assert!(
        select_jdk(Some(&probe_jdk8), std::slice::from_ref(&probe_jdk8), JdkRequirement::HotSpotAny)
            .is_err()
    );

    // JRE 21 (missing javac/keytool) is rejected for `HotSpotGradle` too.
    assert!(
        select_jdk(
            Some(&probe_jre21),
            std::slice::from_ref(&probe_jre21),
            JdkRequirement::HotSpotGradle
        )
        .is_err()
    );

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

    // Error text accurately mentions JDK 17–23.
    let err_gradle = select_jdk(
        Some(&probe_hotspot_25),
        std::slice::from_ref(&probe_hotspot_25),
        JdkRequirement::HotSpotGradle,
    )
    .expect_err("must reject JDK 25 for Gradle");
    assert!(err_gradle.contains("JDK 17–23"), "got: {err_gradle}");

    // `jdk_tool` resolves `<JAVA_HOME>/bin/<tool>`.
    let tool = jdk_tool(
        &SelectedJdk {
            java_home: Some(PathBuf::from("/opt/temurin21")),
            switched: true,
            info: JavaVersionInfo { is_openj9: false, major: Some(21) },
        },
        "javac",
    );
    assert!(tool.starts_with(Path::new("/opt/temurin21/bin")));
}

#[test]
fn version_sorting_prereleases_windows_ndk_clang_and_sdk_ninja() {
    assert_eq!(compare_version_names("28.2.13676358", "27.1.12297006"), Ordering::Greater);
    assert_eq!(compare_version_names("android-36.1", "android-36"), Ordering::Greater);
    assert_eq!(compare_version_names("android-35", "android-9"), Ordering::Greater);
    assert_eq!(compare_version_names("35.0.0-rc1", "35.0.0"), Ordering::Less);
    assert_eq!(compare_version_names("35.0.0-alpha1", "35.0.0-rc1"), Ordering::Less);
    assert_eq!(compare_version_names("35.0.0-rc2", "35.0.0-rc1"), Ordering::Greater);

    let tmp = std::env::temp_dir().join(format!("nv-android-tools-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let sdk_a = tmp.join("sdk-a");
    let sdk_b = tmp.join("sdk-b");
    fs::create_dir_all(&sdk_a).unwrap();
    fs::create_dir_all(&sdk_b).unwrap();
    assert_eq!(detect_android_sdk_root_from(Some(&sdk_a), Some(&sdk_b), None).unwrap(), sdk_a);
    assert_eq!(detect_android_sdk_root_from(None, Some(&sdk_b), None).unwrap(), sdk_b);
    assert!(detect_android_sdk_root_from(None, None, Some(&tmp)).is_err());

    // Windows NDK clang must ONLY pick `-clang.cmd` (never POSIX `-clang`).
    let ndk_bin = tmp.join("ndk-bin");
    fs::create_dir_all(&ndk_bin).unwrap();
    let posix_24 = ndk_bin.join("aarch64-linux-android24-clang");
    let win_21 = ndk_bin.join("aarch64-linux-android21-clang.cmd");
    fs::write(&posix_24, "#!/bin/sh\n").unwrap();
    fs::write(&win_21, "@echo off\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&posix_24, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert_eq!(locate_ndk_clang_in(&ndk_bin, "aarch64-linux-android", 24, true).unwrap(), win_21);
    assert_eq!(locate_ndk_clang_in(&ndk_bin, "aarch64-linux-android", 24, false).unwrap(), posix_24);
    // Non-ARM64 ABIs must NEVER fall back to aarch64-linux-android wrappers.
    assert!(locate_ndk_clang_in(&ndk_bin, "x86_64-linux-android", 24, false).is_err());
    let x86_21 = ndk_bin.join("x86_64-linux-android21-clang");
    fs::write(&x86_21, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&x86_21, fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert_eq!(locate_ndk_clang_in(&ndk_bin, "x86_64-linux-android", 24, false).unwrap(), x86_21);

    // Bundled Android SDK Ninja fallback + `-DCMAKE_MAKE_PROGRAM`.
    let ninja_old = sdk_a.join("cmake/3.22.1/bin/ninja.exe");
    let ninja_new = sdk_a.join("cmake/3.31.5/bin/ninja.exe");
    fs::create_dir_all(ninja_old.parent().unwrap()).unwrap();
    fs::create_dir_all(ninja_new.parent().unwrap()).unwrap();
    fs::write(&ninja_old, b"mz").unwrap();
    fs::write(&ninja_new, b"mz").unwrap();
    let found_ninja = find_bundled_sdk_ninja(&sdk_a, true).unwrap();
    assert_eq!(found_ninja, ninja_new);

    let cfg = android_cmake_configure_args(
        &Path::new("/sdk").join(ANDROID_JNI_CMAKE_DIR),
        &android_shell_cache_dir(
            Path::new("/target"),
            26,
            crate::cargo_env::BuildProfile::Release,
            true,
            None,
            &[],
        ),
        Path::new("/ndk/android.toolchain.cmake"),
        26,
        crate::cargo_env::BuildProfile::Release,
        &[],
        Path::new("/target/libnv_runtime.a"),
        false,
        Path::new("/target/libnativeview_image.so"),
        &NinjaLocation::Bundled(found_ninja.clone()),
    );
    assert!(cfg.iter().any(|arg| arg.replace('\\', "/") == "/target/nv-hosts/android-shell-arm64-v8a-api26-release"));
    assert!(cfg.contains(&format!("-DCMAKE_MAKE_PROGRAM={}", found_ninja.display())));
    assert!(cfg.contains(&"-DNV_IMAGE_CACHE_PREBUILT_LIB=/target/libnativeview_image.so".to_owned()));

    // Java `.properties` escaping for Windows drive letters, backslashes, `=`, and leading spaces.
    assert_eq!(
        escape_properties_path(Path::new(r" C:\opt\Android:Sdk=1")),
        r"\ C\:\\opt\\Android\:Sdk\=1"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn pure_rust_zip_appender_gradle_apk_metadata_and_copy_if_changed() {
    let tmp = std::env::temp_dir().join(format!("nv-android-zip-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    // Create a minimal valid empty ZIP (22-byte EOCD) and append stored entries.
    let apk = tmp.join("test.apk");
    let mut empty_eocd = Vec::new();
    empty_eocd.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    empty_eocd.extend_from_slice(&[0u8; 18]);
    fs::write(&apk, &empty_eocd).unwrap();

    append_stored_entries_to_zip(
        &apk,
        &[("classes.dex", b"dex\n035\0payload"), ("lib/arm64-v8a/libnv_app.so", b"\x7fELFso")],
    )
    .expect("append stored entries");

    let bytes = fs::read(&apk).unwrap();
    // Verify EOCD entry count == 2 and both entry names + payloads exist.
    let eocd = bytes.len() - 22;
    assert_eq!(u32::from_le_bytes(bytes[eocd..eocd + 4].try_into().unwrap()), 0x0605_4B50);
    assert_eq!(u16::from_le_bytes(bytes[eocd + 10..eocd + 12].try_into().unwrap()), 2);
    assert!(bytes.windows(b"classes.dex".len()).any(|w| w == b"classes.dex"));
    assert!(
        bytes
            .windows(b"lib/arm64-v8a/libnv_app.so".len())
            .any(|w| w == b"lib/arm64-v8a/libnv_app.so")
    );

    // `find_gradle_apk` prefers `output-metadata.json` and avoids `-unsigned.apk`.
    let out_dir = tmp.join("gradle-out");
    fs::create_dir_all(&out_dir).unwrap();
    fs::write(out_dir.join("app-release-unsigned.apk"), b"unsigned").unwrap();
    fs::write(out_dir.join("app-release.apk"), b"signed").unwrap();
    assert_eq!(find_gradle_apk(&out_dir).unwrap(), out_dir.join("app-release.apk"));

    fs::write(out_dir.join("custom-meta.apk"), b"meta").unwrap();
    fs::write(
        out_dir.join("output-metadata.json"),
        r#"{"elements":[{"outputFile":"custom-meta.apk"}]}"#,
    )
    .unwrap();
    assert_eq!(find_gradle_apk(&out_dir).unwrap(), out_dir.join("custom-meta.apk"));

    // `copy_if_changed` skips identical overwrites and copies when bytes change.
    let src = tmp.join("src.so");
    let dst = tmp.join("dst.so");
    fs::write(&src, b"abc").unwrap();
    assert!(copy_if_changed(&src, &dst).unwrap());
    assert!(!copy_if_changed(&src, &dst).unwrap());
    fs::write(&src, b"abcd").unwrap();
    assert!(copy_if_changed(&src, &dst).unwrap());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn adb_device_selection_and_am_start_validation() {
    assert_eq!(
        parse_adb_devices_output("List of devices attached\nemulator-5554\tdevice\n").unwrap(),
        "emulator-5554"
    );

    let multi = parse_adb_devices_output(
        "List of devices attached\nemulator-5554\tdevice\nR5CT123\tdevice\n",
    )
    .expect_err("must fail when >1 device is online");
    assert!(multi.contains("emulator-5554") && multi.contains("R5CT123"), "got: {multi}");

    let unauth = parse_adb_devices_output(
        "List of devices attached\nR5CT123\tunauthorized\nemulator-5556\toffline\n",
    )
    .expect_err("must fail when no device is ready");
    assert!(unauth.contains("unauthorized") && unauth.contains("offline"), "got: {unauth}");

    assert!(validate_am_start_output("Starting: Intent { ... }\nStatus: ok\nComplete\n", "").is_ok());
    assert!(
        validate_am_start_output(
            "Starting: Intent { ... }\nError type 3\nError: Activity class {io.github.nativeview/.MainActivity} does not exist.\n",
            ""
        )
        .is_err()
    );
    assert!(validate_am_start_output("", "java.lang.SecurityException: Permission Denial").is_err());
    assert!(validate_am_start_output("Starting: Intent { ... }\n", "").is_err());
}

#[test]
fn pack_include_builds_parse_from_pack_settings() {
    let settings = "if (gradle.parent == null) {\n    includeBuild(\"../../core/host-java\") { name = \"nativeview-host-java\" }\n    // includeBuild(\"x\")\n    includeBuild(\"../../modules/context-menu/compose\") { name = \"nativeview-context-menu-compose\" }\n}\n";
    assert_eq!(
        parse_pack_include_builds(settings),
        vec![
            ("packages/core/host-java".to_owned(), "nativeview-host-java".to_owned()),
            ("packages/modules/context-menu/compose".to_owned(), "nativeview-context-menu-compose".to_owned()),
        ]
    );
    let missing = standard_android_pack_builds(Path::new("/nonexistent-nv-sdk")).unwrap_err();
    assert!(missing.contains("settings.gradle.kts"), "got: {missing}");
}

/// An included build takes no plugin version from the application that includes it.
#[test]
fn every_pack_build_names_its_plugin_versions() {
    let sdk = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    for (rel, _) in standard_android_pack_builds(&sdk).unwrap() {
        let build = fs::read_to_string(sdk.join(&rel).join("build.gradle.kts")).unwrap();
        let settings = fs::read_to_string(sdk.join(&rel).join("settings.gradle.kts")).unwrap();
        for plugin in ["com.android.library", "org.jetbrains.kotlin.android", "org.jetbrains.kotlin.plugin.compose"] {
            let id = format!("id(\"{plugin}\")");
            let named = settings.contains(&format!("{id} version")) || build.contains(&format!("{id} version"));
            assert!(!build.contains(&id) || named, "{rel}/settings.gradle.kts names no version of {plugin}");
        }
    }
}

#[test]
fn synthesizes_compose_gradle_projects_for_base_and_camera_apps() {
    // The SDK is this checkout: the includes come from the pack's own `settings.gradle.kts`.
    let sdk_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").canonicalize().unwrap();
    let sdk = sdk_root.as_path();
    let android_sdk = Path::new("/opt/android-sdk");

    let base_manifest = NvManifest::parse_toml(
        r#"
[app]
name = "NV App Scene Demo"
id = "io.github.nativeview.appscene.demo"
multi_scene = true
pip = true

[app.shell]
android = "compose"
"#,
    )
    .unwrap();
    let base_info = ManifestAppInfo::new("nativeview-example-app-scene-demo", "0.1.0", "nativeview_app_scene_demo");

    let base_settings = render_compose_settings_gradle(sdk, &base_info.lib_name, false)
        .unwrap()
        .replace("\\\\", "/")
        .replace(&sdk.display().to_string().replace('\\', "/"), "/opt/nv-sdk");
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/backends/compose\")"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/image/android\") { name = \"nativeview-image-android\" }"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/image/compose\") { name = \"nativeview-image-compose\" }"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/media-fit/android\") { name = \"nativeview-media-fit-android\" }"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/svg/android\")"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/svg/compose\")"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/canvas/android\")"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/canvas/compose\")"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/button/android\") { name = \"nativeview-button-android\" }"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/button/compose\") { name = \"nativeview-button-compose\" }"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/text-input/android\") { name = \"nativeview-text-input-android\" }"));
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/modules/text-input/compose\") { name = \"nativeview-text-input-compose\" }"));
    for rel in [
        "packages/modules/gpu-canvas/android",
        "packages/modules/gpu-canvas/compose",
        "packages/modules/haptics/compose",
        "packages/modules/native-component/android",
        "packages/modules/native-component/compose",
        "packages/modules/shader/android",
        "packages/modules/shader/compose",
        "packages/modules/share/android",
        "packages/modules/video/android",
        "packages/modules/video/compose",
        "packages/modules/webview/android",
        "packages/modules/context-menu/android",
        "packages/modules/context-menu/compose",
    ] {
        assert!(base_settings.contains(rel), "missing transitive includeBuild: {rel}");
    }
    assert!(base_settings.contains("includeBuild(\"/opt/nv-sdk/packages/packs/standard-android\")"));
    assert!(!base_settings.contains("io.github.nativeview:camera"));

    let base_gradle =
        render_compose_build_gradle("io.github.nativeview.appscene.demo", &base_manifest, &base_info, false);
    assert!(base_gradle.contains("id(\"com.android.application\") version \"8.8.2\""));
    assert!(base_gradle.contains("id(\"org.jetbrains.kotlin.android\") version \"2.1.10\""));
    assert!(base_gradle.contains("applicationId = \"io.github.nativeview.appscene.demo\""));
    assert!(base_gradle.contains("implementation(\"io.github.nativeview:nativeview-standard-android\")"));
    assert!(!base_gradle.contains("implementation(\"io.github.nativeview:camera\")"));

    let base_kt = render_compose_main_activity("io.github.nativeview.appscene.demo", false);
    assert!(base_kt.contains("class MainActivity : NvHostActivity()"));
    assert!(!base_kt.contains("EXTRA_APP_PATH"));
    assert!(base_kt.contains("intent?.let"));
    assert!(base_kt.contains("EXTRA_NV_SURFACE_KEY"));
    assert!(base_kt.contains("EXTRA_NV_SURFACE_TITLE"));
    assert!(base_kt.contains("controller?.setProps"));
    assert!(!base_kt.contains("CameraHostBridge"));

    let cam_manifest = NvManifest::parse_toml(
        r#"
[app]
name = "NV Camera Demo"
id = "io.github.nativeview.camera.demo"

[app.shell]
android = "compose"

[android]
min_sdk = 26
target_sdk = 35
permissions = ["android.permission.CAMERA", "android.permission.RECORD_AUDIO"]
"#,
    )
    .unwrap();
    let cam_info = ManifestAppInfo::new("nativeview-example-camera-demo", "0.1.0", "nativeview_camera_demo");

    let tmp = std::env::temp_dir().join(format!("nv-compose-synth-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let proj = synthesize_compose_project(
        &tmp,
        &tmp,
        sdk,
        android_sdk,
        &cam_manifest,
        &cam_info,
        &["camera".to_owned()],
    )
    .expect("synthesize camera compose project");

    let settings = fs::read_to_string(&proj.settings_gradle).unwrap();
    assert!(settings.replace("\\\\", "/").contains("packages/modules/camera/android"));
    assert!(settings.contains("io.github.nativeview:camera"));

    let gradle = fs::read_to_string(&proj.build_gradle).unwrap();
    assert!(gradle.contains("minSdk = 26"));
    assert!(gradle.contains("implementation(\"io.github.nativeview:camera\")"));

    let kt = fs::read_to_string(&proj.main_activity_kt).unwrap();
    assert!(kt.contains("package io.github.nativeview.camera.demo"));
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
    let renamed = NvManifest::parse_toml("[app]\nid = \"io.github.nativeview.camera.v2\"\n").unwrap();
    let proj2 =
        synthesize_compose_project(&tmp, &tmp, sdk, android_sdk, &renamed, &cam_info, &[]).unwrap();
    assert!(!old_kt.exists(), "stale MainActivity.kt must be removed");
    assert!(proj2.main_activity_kt.is_file());

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn android_shell_resolution_and_dry_run_plans_cover_view_and_compose() {
    let default_manifest = NvManifest::default();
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
        android_launch_component("io.github.nativeview.demo", AndroidShell::View),
        "io.github.nativeview.demo/io.github.nativeview.android.NvMainActivity"
    );
    assert_eq!(
        android_launch_component("io.github.nativeview.demo", AndroidShell::Compose),
        "io.github.nativeview.demo/.MainActivity"
    );
    assert_eq!(
        android_apk_output_path(Path::new("/out"), "nv_demo", false),
        PathBuf::from("/out/nv_demo-debug.apk")
    );
    assert_eq!(
        android_apk_output_path(Path::new("/out"), "nv_demo", true),
        PathBuf::from("/out/nv_demo-release.apk")
    );

    let root = cargo_env::find_workspace_root();
    let scene_dir = root.join("packages/modules/app-scene/example");
    let cam_dir = root.join("packages/modules/camera/example");

    let view_plan = run_build_command(
        AppBuildOptions {
            app_path: Some(scene_dir),
            package: None,
            target: Some("android".into()),
            shell: Some("view".into()),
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
    .expect("android view dry-run");
    assert!(view_plan.contains("target:   android (shell=view)"));
    assert!(view_plan.contains(&format!("-S {}", root.join(ANDROID_JNI_CMAKE_DIR).display())));
    assert!(!view_plan.contains("/hosts/android-shell"));
    assert!(view_plan.contains("android-shell-arm64-v8a-api24-debug"));
    assert!(view_plan.contains("--target aarch64-linux-android"));
    assert!(view_plan.contains("-p nativeview-image"));
    assert!(view_plan.contains("-DNV_IMAGE_CACHE_PREBUILT_LIB="));
    assert!(view_plan.contains("libnativeview_image.so"));
    assert!(view_plan.contains("javac --release 11"));
    assert!(view_plan.contains("d8 --min-api 24"));
    assert!(view_plan.contains("aapt2 link"));
    assert!(view_plan.contains("nativeview_app_scene_demo-debug.apk"));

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
            ..Default::default()
        },
        &root,
    )
    .expect("android compose run dry-run");
    assert!(compose_run.contains("target:   android (shell=compose)"));
    assert!(compose_run.contains(&format!("-S {}", root.join(ANDROID_JNI_CMAKE_DIR).display())));
    assert!(!compose_run.contains("/hosts/android-shell"));
    assert!(compose_run.contains("io.github.nativeview:nativeview-standard-android, io.github.nativeview:camera"));
    assert!(compose_run.contains("assembleRelease --no-daemon"));
    assert!(!compose_run.contains("-PnvSkipCodegen"));
    assert!(compose_run.contains("nativeview_camera_demo-release.apk"));
    assert!(compose_run.contains("adb -s emulator-5554 install -r"));
    assert!(
        compose_run
            .contains("adb -s emulator-5554 shell am start -W -n io.github.nativeview.camera.demo/.MainActivity")
    );
}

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
