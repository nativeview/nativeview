use std::fs;

use crate::build::pipeline::{run_build_command, AppBuildOptions};
use crate::cargo_env;

#[test]
fn rn_kit_podspec_and_android_autolinking_contracts() {
    let root = cargo_env::find_workspace_root();
    let rn_kit = root.join("hosts/rn-kit");

    let podspec = fs::read_to_string(rn_kit.join("NativeViewReactNative.podspec")).expect("podspec");
    assert!(
        podspec.contains(r#"header_mappings_dir = "ios/nv-host/include""#),
        "NativeViewReactNative.podspec must expose nested C++ headers via header_mappings_dir"
    );
    assert!(
        !podspec.contains("hosts/rn-kit"),
        "NativeViewReactNative.podspec must not hardcode monorepo-relative hosts/rn-kit paths"
    );
    assert!(
        !podspec.contains("NvRuntimeAnchor"),
        "NativeViewReactNative.podspec must not compile dead NvRuntimeAnchor"
    );
    assert!(!rn_kit.join("ios/NvRuntimeAnchor.h").exists());
    assert!(!rn_kit.join("ios/RuntimeAnchor.m").exists());

    let rn_pkg_java = fs::read_to_string(
        rn_kit.join("android/src/main/java/io/github/nativeview/react_native/NvReactNativePackage.java"),
    )
    .expect("NvReactNativePackage.java for RN Android autolinking");
    assert!(rn_pkg_java.contains("extends BaseReactPackage"));

    let kit_gradle = fs::read_to_string(rn_kit.join("android/build.gradle")).expect("build.gradle");
    assert!(
        kit_gradle.contains("projectDir.canonicalFile"),
        "hosts/rn-kit/android/build.gradle must canonicalize projectDir for symlinked file: deps"
    );
    assert!(
        kit_gradle.contains(r#"new File(nvKitAndroidDir, "nv-host/java")"#),
        "hosts/rn-kit/android/build.gradle must prefer staged android/nv-host/java for non-symlinked installs"
    );
    assert!(kit_gradle.contains("com.facebook.react:react-android"));

    let rn_kit_stage = std::env::temp_dir().join(format!("nv-rn-kit-stage-{}", std::process::id()));
    let _ = fs::remove_dir_all(&rn_kit_stage);
    run_build_command(
        AppBuildOptions {
            app_path: None,
            package: None,
            target: None,
            shell: None,
            kit: Some("rn".into()),
            platforms: Some("none".into()),
            release: false,
            out: Some(rn_kit_stage.clone()),
            sdk_root: Some(root.clone()),
            dry_run: false,
            ..Default::default()
        },
        &root,
    )
    .expect("rn kit --platforms none staging succeeds");
    assert!(
        rn_kit_stage
            .join("android/nv-host/java/io/github/nativeview/android/NvAndroidViewSurface.java")
            .is_file()
    );
    let _ = fs::remove_dir_all(&rn_kit_stage);

    let example = rn_kit.join("example");
    assert!(example.join("ios/NvRnKitExample.xcodeproj/project.pbxproj").is_file());
    assert!(example.join("ios/NvRnKitExample/AppDelegate.swift").is_file());
    assert!(example.join("android/gradlew").is_file());
    assert!(example.join("android/gradle.properties").is_file());
    assert!(
        example
            .join("android/app/src/main/java/io/github/nativeview/rn_kit_example/MainApplication.kt")
            .is_file()
    );
    let tsconfig = fs::read_to_string(example.join("tsconfig.json")).expect("tsconfig.json");
    assert!(tsconfig.contains(r#""preserveSymlinks": true"#));
}
