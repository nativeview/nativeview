use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{
    AndroidArtifactFormat, AndroidShell, ManifestAppInfo, NvManifest,
};

use super::*;
use crate::build::android::multi_abi::{
    android_abi_rust_triple, android_multi_abi_cmake_args, ndk_clang_prefix_for_triple,
    ndk_sysroot_lib_dir_for_triple, resolve_android_abis, stage_multi_abi_jnilibs,
    AndroidAbiNativeLibs,
};
use crate::build::android::tools::NinjaLocation;
use crate::build::package::zip::{write_zip_entries, ZipCompression, ZipEntryInput};
use crate::build::signing::android::{AndroidReleaseSigning, ResolvedAndroidSigning};
use crate::build::signing::SecretValue;
use crate::cargo_env::BuildProfile;

fn sample_android_manifest(distribution: &str, extra_perm: &str) -> NvManifest {
    NvManifest::parse_toml(&format!(
        r#"
[app]
name = "Acme Mobile"
id = "com.acme.mobile"
executable = "AcmeMobile"

[android]
min_sdk = 24
target_sdk = 35
abis = ["arm64-v8a", "x86_64"]
{extra_perm}

[android.updater]
distribution = "{distribution}"

[package.android]
formats = ["apk", "aab"]
"#
    ))
    .expect("parse android manifest")
}

#[test]
fn multi_abi_resolution_mapping_cmake_args_and_jnilibs_staging() {
    let manifest = sample_android_manifest("play", "");
    assert_eq!(
        resolve_android_abis(&manifest, None).unwrap(),
        vec!["arm64-v8a", "x86_64"]
    );
    let override_abis = vec![
        "armeabi-v7a".to_owned(),
        "x86".to_owned(),
        "armeabi-v7a".to_owned(),
    ];
    assert_eq!(
        resolve_android_abis(&manifest, Some(&override_abis)).unwrap(),
        vec!["armeabi-v7a", "x86"]
    );
    assert!(resolve_android_abis(&manifest, Some(&["mips64".to_owned()])).is_err());

    assert_eq!(android_abi_rust_triple("arm64-v8a"), Some("aarch64-linux-android"));
    assert_eq!(android_abi_rust_triple("x86_64"), Some("x86_64-linux-android"));
    assert_eq!(android_abi_rust_triple("armeabi-v7a"), Some("armv7-linux-androideabi"));
    assert_eq!(android_abi_rust_triple("x86"), Some("i686-linux-android"));
    assert_eq!(ndk_clang_prefix_for_triple("armv7-linux-androideabi"), "armv7a-linux-androideabi");
    assert_eq!(ndk_sysroot_lib_dir_for_triple("armv7-linux-androideabi"), "arm-linux-androideabi");

    let cfg = android_multi_abi_cmake_args(
        Path::new("/sdk/jni"),
        Path::new("/cache/armeabi-v7a"),
        Path::new("/ndk/android.toolchain.cmake"),
        "armeabi-v7a",
        24,
        BuildProfile::Release,
        &["camera".to_owned()],
        Path::new("/target/libnv_runtime.a"),
        true,
        false,
        Path::new("/target/libnativeview_image.so"),
        &NinjaLocation::OnPath,
    );
    assert!(cfg.contains(&"-DANDROID_ABI=armeabi-v7a".to_owned()));
    assert!(cfg.contains(&"-DNV_STATIC_APP=1".to_owned()));
    assert!(cfg.contains(&"-DNV_MODULES=camera".to_owned()));

    // `stage_multi_abi_jnilibs` stages all requested ABIs and prunes stale ABI dirs.
    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("src");
    fs::create_dir_all(&src).unwrap();
    let shell_so = src.join("libnv_android_shell.so");
    let image_so = src.join("libnativeview_image.so");
    let app_so = src.join("libnv_app.so");
    let cxx_so = src.join("libc++_shared.so");
    for f in [&shell_so, &image_so, &app_so, &cxx_so] {
        fs::write(f, b"\x7fELF").unwrap();
    }

    let jni_root = tmp.path().join("jniLibs");
    fs::create_dir_all(jni_root.join("x86")).unwrap();
    fs::write(jni_root.join("x86/stale.so"), b"old").unwrap();

    let built = vec![
        AndroidAbiNativeLibs {
            abi: "arm64-v8a".to_owned(),
            shell_so: shell_so.clone(),
            image_so: image_so.clone(),
            payload_so: Some(("libnv_app.so".to_owned(), app_so.clone())),
            libcxx_shared: cxx_so.clone(),
        },
        AndroidAbiNativeLibs {
            abi: "x86_64".to_owned(),
            shell_so,
            image_so,
            payload_so: Some(("libnv_app.so".to_owned(), app_so)),
            libcxx_shared: cxx_so,
        },
    ];
    stage_multi_abi_jnilibs(&jni_root, &built).expect("stage jniLibs");
    assert!(jni_root.join("arm64-v8a/libnv_android_shell.so").is_file());
    assert!(jni_root.join("arm64-v8a/libnv_app.so").is_file());
    assert!(jni_root.join("arm64-v8a/libc++_shared.so").is_file());
    assert!(jni_root.join("x86_64/libnativeview_image.so").is_file());
    assert!(!jni_root.join("x86").exists(), "stale ABI directory must be pruned");
}

#[test]
fn distribution_policy_aab_detection_and_dry_run_plan() {
    let play_manifest = sample_android_manifest("play", "");
    assert!(validate_android_distribution_policy(&play_manifest).is_ok());

    let mut play_with_sideload = play_manifest.clone();
    play_with_sideload.android.permissions.push(nativeview_cli::manifest::AndroidPermission {
        name: "android.permission.REQUEST_INSTALL_PACKAGES".to_owned(),
        max_sdk: None,
    });
    let err = validate_android_distribution_policy(&play_with_sideload)
        .expect_err("play must reject REQUEST_INSTALL_PACKAGES");
    assert!(err.contains("REQUEST_INSTALL_PACKAGES"));

    let direct_manifest = sample_android_manifest(
        "direct",
        "permissions = [\"android.permission.REQUEST_INSTALL_PACKAGES\"]",
    );
    assert!(validate_android_distribution_policy(&direct_manifest).is_ok());

    // `aab_has_jar_signature` distinguishes signed vs unsigned AAB ZIP archives.
    let tmp = tempfile::tempdir().expect("tempdir");
    let unsigned_aab = tmp.path().join("unsigned.aab");
    write_zip_entries(
        &[ZipEntryInput {
            path: "base/manifest/AndroidManifest.xml".to_owned(),
            data: b"proto".to_vec(),
            unix_mode: 0o100_644,
            compression: ZipCompression::Store,
        }],
        &unsigned_aab,
    )
    .unwrap();
    assert!(!aab_has_jar_signature(&unsigned_aab));

    let signed_aab = tmp.path().join("signed.aab");
    write_zip_entries(
        &[
            ZipEntryInput {
                path: "META-INF/CERT.RSA".to_owned(),
                data: b"pkcs7".to_vec(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
            ZipEntryInput {
                path: "base/dex/classes.dex".to_owned(),
                data: b"dex".to_vec(),
                unix_mode: 0o100_644,
                compression: ZipCompression::Store,
            },
        ],
        &signed_aab,
    )
    .unwrap();
    assert!(aab_has_jar_signature(&signed_aab));

    // Dry-run plan for release-signed Compose `.apk` + `.aab` includes `bundleRelease` + `jarsigner`.
    let info = ManifestAppInfo::new("acme-mobile", "2.0.0", "acme_mobile");
    let release_signing = ResolvedAndroidSigning::Release(AndroidReleaseSigning {
        keystore: PathBuf::from("/tmp/release.jks"),
        key_alias: "release".to_owned(),
        store_password: SecretValue::new("NV_SIGN_ANDROID_STORE_PASS", "super-secret-store"),
        key_password: SecretValue::new("NV_SIGN_ANDROID_KEY_PASS", "super-secret-key"),
        format: AndroidArtifactFormat::Aab,
        v1_signing: None,
        v2_signing: Some(true),
        v3_signing: Some(true),
        v4_signing: None,
    });
    let plan = format_android_package_plan(
        Path::new("/tmp/android-out"),
        &play_manifest,
        &info,
        AndroidShell::Compose,
        &[],
        None,
        true,
        &release_signing,
    )
    .expect("android plan");
    assert!(plan.contains("arm64-v8a, x86_64"));
    assert!(plan.contains("distribution  play"));
    assert!(plan.contains("assembleRelease bundleRelease"));
    assert!(plan.contains("AcmeMobile-v2.0.0.apk"));
    assert!(plan.contains("AcmeMobile-v2.0.0.aab"));
    assert!(plan.contains("jarsigner"));
    assert!(!plan.contains("super-secret-store"));
    assert!(!plan.contains("super-secret-key"));

    // View shell rejects `.aab` format clearly.
    assert!(format_android_package_plan(
        Path::new("/tmp/android-out"),
        &play_manifest,
        &info,
        AndroidShell::View,
        &[PackageFormat::Aab],
        None,
        true,
        &release_signing,
    )
    .is_err());

    // View shell rejects multi-ABI `.apk` requests instead of mislabeling a single-ABI APK.
    let multi_err = format_android_package_plan(
        Path::new("/tmp/android-out"),
        &play_manifest,
        &info,
        AndroidShell::View,
        &[PackageFormat::Apk],
        None,
        true,
        &release_signing,
    )
    .expect_err("View shell must reject multi-ABI packaging");
    assert!(multi_err.contains("single ABI") && multi_err.contains("--shell compose"), "{multi_err}");

    // View shell succeeds when explicitly scoped to a single ABI.
    let single_abi = vec!["arm64-v8a".to_owned()];
    let view_plan = format_android_package_plan(
        Path::new("/tmp/android-out"),
        &play_manifest,
        &info,
        AndroidShell::View,
        &[PackageFormat::Apk],
        Some(&single_abi),
        true,
        &release_signing,
    )
    .expect("single-ABI View shell plan succeeds");
    assert!(view_plan.contains("abis          arm64-v8a"));
}
