//! Unit tests for App Store / Play Store packaging hygiene (`permissions`, `elf_align`,
//! `r8_rules`, and `xcframework_abi`).

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ModulePermission, NvManifest, PermissionPlatforms};

use super::elf_align::{
    abi_requires_16kb_alignment, push_android_16kb_rustc_args, verify_elf_bytes_16kb_alignment,
    verify_jnilibs_dir_16kb, ANDROID_16KB_PAGE_SIZE,
};
use super::permissions::{prune_unreachable_permissions, verify_apple_purpose_strings};
use super::r8_rules::{
    extract_jni_requirements_from_cpp, parse_keep_rules, proguard_class_matches,
    render_compose_proguard_rules, verify_keep_rules_cover, verify_sdk_android_r8_keep_rules,
    RequiredJniKeep,
};
use super::xcframework_abi::{
    build_swift_xcframework_archive_args, validate_swift_xcframework_archive_args,
    validate_xcframework_swift_abi_stability, SwiftXcframeworkSliceSpec,
};
use crate::cargo_env::find_workspace_root;

// ===========================================================================
// Synthetic ELF fixture builder (ELF64 & ELF32, LE/BE)
// ===========================================================================

struct SynthPhdr {
    p_type: u32,
    p_offset: u64,
    p_vaddr: u64,
    p_align: u64,
}

fn build_synthetic_elf64_le(phdrs: &[SynthPhdr]) -> Vec<u8> {
    let ehdr_size: usize = 64;
    let phentsize: usize = 56;
    let mut buf = vec![0u8; ehdr_size + phdrs.len() * phentsize];
    buf[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    buf[4] = 2; // ELFCLASS64
    buf[5] = 1; // ELFDATA2LSB
    buf[6] = 1; // EV_CURRENT
    buf[32..40].copy_from_slice(&(ehdr_size as u64).to_le_bytes()); // e_phoff
    buf[54..56].copy_from_slice(&(phentsize as u16).to_le_bytes()); // e_phentsize
    buf[56..58].copy_from_slice(&(phdrs.len() as u16).to_le_bytes()); // e_phnum
    for (i, ph) in phdrs.iter().enumerate() {
        let base = ehdr_size + i * phentsize;
        buf[base..base + 4].copy_from_slice(&ph.p_type.to_le_bytes());
        buf[base + 8..base + 16].copy_from_slice(&ph.p_offset.to_le_bytes());
        buf[base + 16..base + 24].copy_from_slice(&ph.p_vaddr.to_le_bytes());
        buf[base + 48..base + 56].copy_from_slice(&ph.p_align.to_le_bytes());
    }
    buf
}

fn build_synthetic_elf32_le(phdrs: &[SynthPhdr]) -> Vec<u8> {
    let ehdr_size: usize = 52;
    let phentsize: usize = 32;
    let mut buf = vec![0u8; ehdr_size + phdrs.len() * phentsize];
    buf[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    buf[4] = 1; // ELFCLASS32
    buf[5] = 1; // ELFDATA2LSB
    buf[6] = 1; // EV_CURRENT
    buf[28..32].copy_from_slice(&(ehdr_size as u32).to_le_bytes());
    buf[42..44].copy_from_slice(&(phentsize as u16).to_le_bytes());
    buf[44..46].copy_from_slice(&(phdrs.len() as u16).to_le_bytes());
    for (i, ph) in phdrs.iter().enumerate() {
        let base = ehdr_size + i * phentsize;
        buf[base..base + 4].copy_from_slice(&ph.p_type.to_le_bytes());
        buf[base + 4..base + 8].copy_from_slice(&(ph.p_offset as u32).to_le_bytes());
        buf[base + 8..base + 12].copy_from_slice(&(ph.p_vaddr as u32).to_le_bytes());
        buf[base + 28..base + 32].copy_from_slice(&(ph.p_align as u32).to_le_bytes());
    }
    buf
}

fn temp_test_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nv-hygiene-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

// ===========================================================================
// 1. Link-time permission reachability pruning & ITMS-90683
// ===========================================================================

#[test]
fn prunes_unreachable_module_permissions_while_keeping_linked_and_custom_ones() {
    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Clinic"

[permissions]
camera = "Scan badges"
face_id = "Unlock records"
notifications = true
haptics = true
location = "Find nearby clinics"
photos = true
local_network = "Pair with local dev host"

[android]
min_sdk = 33
target_sdk = 35
"#,
    )
    .expect("valid manifest");

    // Linked modules only include `biometrics`; `wire_enabled = false` (release build).
    let linked = vec!["biometrics".to_owned()];
    let mod_perms = vec![ModulePermission {
        key: "face_id".to_owned(),
        platforms: PermissionPlatforms::ALL,
    }];
    let (pruned, report) = prune_unreachable_permissions(&manifest, &linked, &mod_perms, false);

    // Linked (`face_id`) and app-owned (`location`) stay intact.
    assert!(pruned.apple.usage_descriptions.contains_key("NSFaceIDUsageDescription"));
    assert!(pruned.apple.usage_descriptions.contains_key("NSLocationWhenInUseUsageDescription"));
    assert!(pruned.android.permissions.iter().any(|p| p.name == "android.permission.USE_BIOMETRIC"));
    assert!(pruned.android.permissions.iter().any(|p| p.name == "android.permission.ACCESS_FINE_LOCATION"));

    // Unlinked (`camera`, `photos`, `notifications`, `haptics`, `local_network`) are pruned.
    for key in [
        "NSCameraUsageDescription",
        "NSPhotoLibraryUsageDescription",
        "NSLocalNetworkUsageDescription",
    ] {
        assert!(!pruned.apple.usage_descriptions.contains_key(key), "should prune {key}");
        assert!(report.pruned_apple_usage_keys.iter().any(|k| k == key));
    }
    for perm in [
        "android.permission.CAMERA",
        "android.permission.POST_NOTIFICATIONS",
        "android.permission.VIBRATE",
        "android.permission.READ_EXTERNAL_STORAGE",
        "android.permission.ACCESS_WIFI_STATE",
    ] {
        assert!(
            !pruned.android.permissions.iter().any(|p| p.name == perm),
            "should prune Android {perm}"
        );
    }
    assert!(verify_apple_purpose_strings(&pruned, &linked, &mod_perms).is_ok());
}

#[test]
fn prunes_dead_android_max_sdk_permissions_even_when_module_is_linked() {
    let manifest = NvManifest::parse_toml(
        r#"
[permissions]
photos = true
photos_add = true

[android]
min_sdk = 33
target_sdk = 35
"#,
    )
    .expect("valid manifest");

    let linked = vec!["media-picker".to_owned()];
    let (pruned, report) = prune_unreachable_permissions(&manifest, &linked, &[], false);

    // READ_MEDIA_IMAGES / READ_MEDIA_VIDEO stay, while maxSdkVersion=32/28 permissions are dead on API 33+.
    assert!(pruned.android.permissions.iter().any(|p| p.name == "android.permission.READ_MEDIA_IMAGES"));
    assert!(!pruned.android.permissions.iter().any(|p| p.name == "android.permission.READ_EXTERNAL_STORAGE"));
    assert!(!pruned.android.permissions.iter().any(|p| p.name == "android.permission.WRITE_EXTERNAL_STORAGE"));
    assert!(report.pruned_android_permissions.iter().any(|p| p == "android.permission.READ_EXTERNAL_STORAGE"));
}

#[test]
fn itms_90683_rejects_linked_sensitive_apple_capability_without_purpose_string() {
    let manifest = NvManifest::parse_toml("[app]\nname = \"NoPurpose\"\n").unwrap();
    let linked = vec!["camera".to_owned(), "biometrics".to_owned()];
    let err = verify_apple_purpose_strings(&manifest, &linked, &[])
        .expect_err("must reject missing NSCameraUsageDescription and NSFaceIDUsageDescription");
    assert!(err.contains("ITMS-90683"), "{err}");
    assert!(err.contains("NSCameraUsageDescription"), "{err}");
    assert!(err.contains("NSFaceIDUsageDescription"), "{err}");
}

// ===========================================================================
// 2. Android 16 KB ELF PT_LOAD alignment checks
// ===========================================================================

#[test]
fn elf_16kb_alignment_accepts_16k_and_64k_and_rejects_4k_and_misaligned() {
    // 1. Valid ELF64 with 16 KB PT_LOAD + 8-byte aligned PT_DYNAMIC (type 2).
    let ok_16k = build_synthetic_elf64_le(&[
        SynthPhdr { p_type: 1, p_offset: 0x0, p_vaddr: 0x0, p_align: ANDROID_16KB_PAGE_SIZE },
        SynthPhdr { p_type: 1, p_offset: 0x4000, p_vaddr: 0x8000, p_align: 65_536 },
        SynthPhdr { p_type: 2, p_offset: 0x100, p_vaddr: 0x100, p_align: 8 },
    ]);
    verify_elf_bytes_16kb_alignment(&ok_16k, "libok16k.so").expect("16K + 64K PT_LOAD must pass");

    // 2. Valid ELF32 with 16 KB PT_LOAD.
    let ok_32 = build_synthetic_elf32_le(&[SynthPhdr {
        p_type: 1,
        p_offset: 0x0,
        p_vaddr: 0x0,
        p_align: ANDROID_16KB_PAGE_SIZE,
    }]);
    verify_elf_bytes_16kb_alignment(&ok_32, "libok32.so").expect("ELF32 16K must pass");

    // 3. Legacy 4 KB aligned second PT_LOAD fails with actionable diagnostic.
    let bad_4k = build_synthetic_elf64_le(&[
        SynthPhdr { p_type: 1, p_offset: 0x0, p_vaddr: 0x0, p_align: 16_384 },
        SynthPhdr { p_type: 1, p_offset: 0x4000, p_vaddr: 0x4000, p_align: 4_096 },
    ]);
    let err_4k = verify_elf_bytes_16kb_alignment(&bad_4k, "libbad4k.so")
        .expect_err("4K PT_LOAD must fail");
    assert!(err_4k.contains("PT_LOAD segment #1"), "{err_4k}");
    assert!(err_4k.contains("4096"), "{err_4k}");
    assert!(err_4k.contains("-Wl,-z,max-page-size=16384"), "{err_4k}");

    // 4. Incongruent p_offset vs p_vaddr modulo 16384 fails.
    let bad_cong = build_synthetic_elf64_le(&[SynthPhdr {
        p_type: 1,
        p_offset: 0x1000,
        p_vaddr: 0x2000,
        p_align: 16_384,
    }]);
    let err_cong = verify_elf_bytes_16kb_alignment(&bad_cong, "libincongruent.so")
        .expect_err("incongruent segment must fail");
    assert!(err_cong.contains("not congruent modulo 16384"), "{err_cong}");

    // 5. Truncated / non-ELF rejected cleanly.
    assert!(verify_elf_bytes_16kb_alignment(b"NOT_AN_ELF", "junk.so").is_err());
}

#[test]
fn jnilibs_dir_check_enforces_64bit_abis_and_skips_32bit_and_rustc_flag_helper() {
    assert!(abi_requires_16kb_alignment("arm64-v8a"));
    assert!(abi_requires_16kb_alignment("x86_64"));
    assert!(!abi_requires_16kb_alignment("armeabi-v7a"));
    assert!(!abi_requires_16kb_alignment("x86"));

    let mut args = Vec::new();
    push_android_16kb_rustc_args(&mut args, "aarch64-linux-android");
    push_android_16kb_rustc_args(&mut args, "aarch64-linux-android"); // idempotent
    assert_eq!(args, vec!["-C", "link-arg=-Wl,-z,max-page-size=16384"]);
    let mut args32 = Vec::new();
    push_android_16kb_rustc_args(&mut args32, "armv7-linux-androideabi");
    assert!(args32.is_empty());

    let dir = temp_test_dir("jnilibs");
    let arm64 = dir.join("arm64-v8a");
    let armv7 = dir.join("armeabi-v7a");
    fs::create_dir_all(&arm64).unwrap();
    fs::create_dir_all(&armv7).unwrap();

    let elf_16k = build_synthetic_elf64_le(&[SynthPhdr {
        p_type: 1,
        p_offset: 0,
        p_vaddr: 0,
        p_align: 16_384,
    }]);
    let elf_4k = build_synthetic_elf64_le(&[SynthPhdr {
        p_type: 1,
        p_offset: 0,
        p_vaddr: 0,
        p_align: 4_096,
    }]);
    fs::write(arm64.join("libnv_app.so"), &elf_16k).unwrap();
    fs::write(armv7.join("libnv_app.so"), &elf_4k).unwrap();
    verify_jnilibs_dir_16kb(&dir).expect("32-bit 4K + 64-bit 16K must pass");

    fs::write(arm64.join("liblegacy.so"), &elf_4k).unwrap();
    let err = verify_jnilibs_dir_16kb(&dir).expect_err("64-bit 4K must fail");
    assert!(err.contains("liblegacy.so"), "{err}");
    let _ = fs::remove_dir_all(&dir);
}

// ===========================================================================
// 3. R8 / ProGuard keep-rule verification
// ===========================================================================

#[test]
fn r8_rule_parser_and_verifier_catch_missing_jni_and_findclass_entries() {
    assert!(proguard_class_matches("io.github.nativeview.host.NativeRuntime$*", "io.github.nativeview.host.NativeRuntime$HostCallback"));
    assert!(proguard_class_matches("io.github.nativeview.camera.**", "io.github.nativeview.camera.sub.Decoder"));
    assert!(!proguard_class_matches("io.github.nativeview.camera.*", "io.github.nativeview.camera.sub.Decoder"));

    let cpp = r#"
JNIEXPORT jlong JNICALL Java_io_github_nativeview_modules_gpu_1canvas_GpuSurfaceNative_nativeInit(JNIEnv* e, jclass) {
  jclass cls = e->FindClass("io/github/nativeview/host/ParagraphView");
  return 0;
}
"#;
    let reqs = extract_jni_requirements_from_cpp(cpp);
    assert_eq!(
        reqs,
        vec![
            RequiredJniKeep {
                class_name: "io.github.nativeview.host.ParagraphView".to_owned(),
                reason: "JNI FindClass reflection",
                needs_all_members: true,
            },
            RequiredJniKeep {
                class_name: "io.github.nativeview.modules.gpu_canvas.GpuSurfaceNative".to_owned(),
                reason: "JNI native entrypoint",
                needs_all_members: false,
            },
        ]
    );

    let incomplete = parse_keep_rules("-keep class io.github.nativeview.modules.gpu_canvas.GpuSurfaceNative { native <methods>; }\n");
    let err = verify_keep_rules_cover(&incomplete, &reqs, "test").expect_err("ParagraphView missing");
    assert!(err.contains("io.github.nativeview.host.ParagraphView"), "{err}");

    let complete = parse_keep_rules(
        "-keep class io.github.nativeview.modules.gpu_canvas.GpuSurfaceNative { native <methods>; }\n\
         -keep class io.github.nativeview.host.ParagraphView { *; }\n",
    );
    verify_keep_rules_cover(&complete, &reqs, "test").expect("complete rules must pass");

    let compose_rules = render_compose_proguard_rules();
    assert!(compose_rules.contains("io.github.nativeview.host.ParagraphView { *; }"));
    assert!(compose_rules.contains("io.github.nativeview.hybrid.** { *; }"));

    // Overloaded JNI symbols (`__<signature>`) resolve to the owning class, not the signature.
    let overloaded = extract_jni_requirements_from_cpp(
        "JNIEXPORT void JNICALL Java_io_github_nativeview_host_NativeRuntime_completeHostRequest__JJILjava_nio_ByteBuffer_2(JNIEnv* e) {}",
    );
    assert_eq!(
        overloaded,
        vec![RequiredJniKeep {
            class_name: "io.github.nativeview.host.NativeRuntime".to_owned(),
            reason: "JNI native entrypoint",
            needs_all_members: false,
        }]
    );
}

#[test]
fn real_sdk_android_r8_keep_rules_cover_all_core_and_module_jni_entrypoints() {
    let root = find_workspace_root();
    let rules = verify_sdk_android_r8_keep_rules(&root, &[])
        .expect("all shipped SDK core & module consumer-rules.pro must cover JNI entrypoints");
    assert!(!rules.is_empty());
}

// ===========================================================================
// 4. Swift XCFramework ABI stability
// ===========================================================================

#[test]
fn swift_xcframework_archive_args_enforce_distribution_and_skip_install() {
    let args = build_swift_xcframework_archive_args(&SwiftXcframeworkSliceSpec {
        project_or_workspace: Path::new("NativeViewHost.xcodeproj"),
        is_workspace: false,
        scheme: "NativeViewHost",
        configuration: "Release",
        destination: "generic/platform=iOS",
        archive_path: Path::new("build/ios.xcarchive"),
    });
    assert!(args.contains(&"BUILD_LIBRARY_FOR_DISTRIBUTION=YES".to_owned()));
    assert!(args.contains(&"SKIP_INSTALL=NO".to_owned()));
    validate_swift_xcframework_archive_args(&args).expect("generated args must validate");

    // Reject missing or disabled flags.
    let missing_dist = vec!["archive".to_owned(), "SKIP_INSTALL=NO".to_owned()];
    assert!(validate_swift_xcframework_archive_args(&missing_dist)
        .unwrap_err()
        .contains("BUILD_LIBRARY_FOR_DISTRIBUTION=YES"));

    let disabled_dist = vec![
        "archive".to_owned(),
        "BUILD_LIBRARY_FOR_DISTRIBUTION=NO".to_owned(),
        "SKIP_INSTALL=NO".to_owned(),
    ];
    assert!(validate_swift_xcframework_archive_args(&disabled_dist)
        .unwrap_err()
        .contains("BUILD_LIBRARY_FOR_DISTRIBUTION=NO"));

    let bad_skip = vec![
        "archive".to_owned(),
        "BUILD_LIBRARY_FOR_DISTRIBUTION=YES".to_owned(),
        "SKIP_INSTALL=YES".to_owned(),
    ];
    assert!(validate_swift_xcframework_archive_args(&bad_skip)
        .unwrap_err()
        .contains("SKIP_INSTALL=YES"));
}

#[test]
fn xcframework_swift_abi_validator_requires_swiftinterface_on_swift_modules() {
    let dir = temp_test_dir("xcf-abi");
    let xcf = dir.join("Demo.xcframework");
    let sm = xcf.join("ios-arm64/Demo.framework/Modules/Demo.swiftmodule");
    fs::create_dir_all(&sm).unwrap();
    fs::write(xcf.join("Info.plist"), "<plist/>").unwrap();
    fs::write(sm.join("arm64-apple-ios.swiftmodule"), b"binary").unwrap();

    // Missing `.swiftinterface` fails.
    let err = validate_xcframework_swift_abi_stability(&xcf)
        .expect_err("Swift module without .swiftinterface must fail");
    assert!(err.contains("BUILD_LIBRARY_FOR_DISTRIBUTION=YES"), "{err}");

    // `.private.swiftinterface` alone is insufficient (must ship public `.swiftinterface` per arch).
    fs::write(sm.join("arm64-apple-ios.private.swiftinterface"), "// private\n").unwrap();
    assert!(validate_xcframework_swift_abi_stability(&xcf).is_err());

    // Adding public `.swiftinterface` for matching arch passes; adding second binary arch without interface fails.
    fs::write(sm.join("arm64-apple-ios.swiftinterface"), "// swift-interface-format-version: 1.0\n").unwrap();
    validate_xcframework_swift_abi_stability(&xcf).expect("public .swiftinterface must pass");
    fs::write(sm.join("x86_64-apple-ios-simulator.swiftmodule"), b"binary").unwrap();
    assert!(validate_xcframework_swift_abi_stability(&xcf).is_err());
    fs::write(sm.join("x86_64-apple-ios-simulator.swiftinterface"), "// public\n").unwrap();
    validate_xcframework_swift_abi_stability(&xcf).expect("all arches have public .swiftinterface");

    // Pure C/Rust XCFramework without `.swiftmodule` passes.
    let rust_xcf = dir.join("NvRuntime.xcframework");
    fs::create_dir_all(rust_xcf.join("ios-arm64/NvRuntime.framework")).unwrap();
    fs::write(rust_xcf.join("Info.plist"), "<plist/>").unwrap();
    validate_xcframework_swift_abi_stability(&rust_xcf).expect("C/Rust XCFramework must pass");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn explicit_escape_hatches_and_platform_scoped_module_permissions_are_respected() {
    let manifest = NvManifest::parse_toml(
        r#"
[apple]
uses_non_exempt_encryption = false

[apple.usage_descriptions]
NSCameraUsageDescription = "Custom app native AVFoundation scanner"

[android]
version_code = 4200
permissions = ["android.permission.CAMERA"]
"#,
    )
    .expect("manifest with escape hatches");
    let info = nativeview_cli::manifest::ManifestAppInfo::new("demo", "1.2.3", "demo");
    assert_eq!(manifest.resolved_android_version_code(&info).unwrap(), 4200);
    assert!(manifest
        .emit_ios_info_plist(&info)
        .contains("<key>ITSAppUsesNonExemptEncryption</key>\n  <false/>"));
    assert!(manifest
        .emit_android_manifest_xml_for(&info, nativeview_cli::manifest::AndroidShell::View)
        .unwrap()
        .contains("android:versionCode=\"4200\""));

    // Explicit escape hatches are preserved even when NV `camera` module is not linked.
    let (pruned, _) = prune_unreachable_permissions(&manifest, &[], &[], false);
    assert!(pruned.apple.usage_descriptions.contains_key("NSCameraUsageDescription"));
    assert!(pruned.android.permissions.iter().any(|p| p.name == "android.permission.CAMERA"));

    // Platform-scoped module permission (`APPLE` only) keeps Apple key and prunes Android key.
    let lowered = NvManifest::parse_toml("[permissions]\ncamera = true\n").unwrap();
    let apple_only = vec![ModulePermission {
        key: "camera".to_owned(),
        platforms: PermissionPlatforms::APPLE,
    }];
    let (scoped, _) = prune_unreachable_permissions(&lowered, &[], &apple_only, false);
    assert!(scoped.apple.usage_descriptions.contains_key("NSCameraUsageDescription"));
    assert!(!scoped.android.permissions.iter().any(|p| p.name == "android.permission.CAMERA"));
}

#[test]
fn r8_keepclassmembers_alone_does_not_satisfy_findclass_and_archive_16kb_checks_zip_offset() {
    let req = RequiredJniKeep {
        class_name: "io.github.nativeview.host.ParagraphView".to_owned(),
        reason: "JNI FindClass reflection",
        needs_all_members: true,
    };
    let members_only = parse_keep_rules("-keepclassmembers class io.github.nativeview.host.ParagraphView { *; }\n");
    assert!(verify_keep_rules_cover(&members_only, std::slice::from_ref(&req), "members-only").is_err());

    let paired = parse_keep_rules(
        "-keep class io.github.nativeview.host.ParagraphView\n\
         -keepclassmembers class io.github.nativeview.host.ParagraphView { *; }\n",
    );
    verify_keep_rules_cover(&paired, &[req], "paired").expect("-keep + -keepclassmembers passes");

    // Synthetic APK with uncompressed 16K ELF at unaligned ZIP offset fails; compressed AAB passes.
    let dir = temp_test_dir("zip-16k");
    let elf_16k = build_synthetic_elf64_le(&[SynthPhdr {
        p_type: 1, p_offset: 0, p_vaddr: 0, p_align: ANDROID_16KB_PAGE_SIZE,
    }]);
    let unaligned_apk = dir.join("unaligned.apk");
    crate::build::package::zip::write_zip_entries(
        &[crate::build::package::zip::ZipEntryInput {
            path: "lib/arm64-v8a/libnv_app.so".to_owned(),
            data: elf_16k.clone(),
            unix_mode: 0o100_644,
            compression: crate::build::package::zip::ZipCompression::Store,
        }],
        &unaligned_apk,
    )
    .unwrap();
    let zip_err = super::elf_align::verify_android_archive_16kb(&unaligned_apk, false)
        .expect_err("unaligned STORE .so in APK must fail 16KB ZIP check");
    assert!(zip_err.contains("zipalign -P 16"), "{zip_err}");

    let good_aab = dir.join("good.aab");
    crate::build::package::zip::write_zip_entries(
        &[crate::build::package::zip::ZipEntryInput {
            path: "base/lib/arm64-v8a/libnv_app.so".to_owned(),
            data: elf_16k,
            unix_mode: 0o100_644,
            compression: crate::build::package::zip::ZipCompression::Deflate,
        }],
        &good_aab,
    )
    .unwrap();
    super::elf_align::verify_android_archive_16kb(&good_aab, true).expect("16K AAB passes");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn privacy_manifest_exported_ipa_dsym_uuids_and_install_root_schema_checks() {
    let minimal = super::privacy::render_apple_privacy_manifest_xml(&[]);
    assert!(minimal.contains("NSPrivacyAccessedAPICategorySystemBootTime"));
    assert!(minimal.contains("NSPrivacyAccessedAPICategoryUserDefaults"));
    assert!(!minimal.contains("NSPrivacyAccessedAPICategoryDiskSpace"));
    let full = super::privacy::render_apple_privacy_manifest_xml(&["storage".to_owned(), "filesystem".to_owned()]);
    assert!(full.contains("NSPrivacyAccessedAPICategoryUserDefaults"));
    assert!(full.contains("NSPrivacyAccessedAPICategoryDiskSpace"));
    assert!(full.contains("NSPrivacyAccessedAPICategoryFileTimestamp"));

    // Synthetic Mach-O with LC_UUID (0x1B).
    let make_macho_uuid = |uuid: [u8; 16]| -> Vec<u8> {
        let mut out = Vec::with_capacity(56);
        out.extend_from_slice(&0xFEED_FACFu32.to_le_bytes());
        out.extend_from_slice(&0x0100_000Cu32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes()); // ncmds = 1
        out.extend_from_slice(&24u32.to_le_bytes()); // sizeofcmds = 24
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0x1Bu32.to_le_bytes()); // LC_UUID
        out.extend_from_slice(&24u32.to_le_bytes());
        out.extend_from_slice(&uuid);
        out
    };
    let dir = temp_test_dir("apple-privacy-dsym");
    let uuid = [0x11u8; 16];
    let macho = make_macho_uuid(uuid);
    let plist = b"<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>";

    // Exported IPA validation: requires PrivacyInfo.xcprivacy and valid Mach-O.
    let ipa = dir.join("Demo.ipa");
    crate::build::package::zip::write_zip_entries(
        &[
            crate::build::package::zip::ZipEntryInput {
                path: "Payload/Demo.app/Info.plist".to_owned(),
                data: plist.to_vec(),
                unix_mode: 0o100_644,
                compression: crate::build::package::zip::ZipCompression::Store,
            },
            crate::build::package::zip::ZipEntryInput {
                path: "Payload/Demo.app/Demo".to_owned(),
                data: macho.clone(),
                unix_mode: 0o100_755,
                compression: crate::build::package::zip::ZipCompression::Store,
            },
            crate::build::package::zip::ZipEntryInput {
                path: "Payload/Demo.app/PrivacyInfo.xcprivacy".to_owned(),
                data: minimal.as_bytes().to_vec(),
                unix_mode: 0o100_644,
                compression: crate::build::package::zip::ZipCompression::Store,
            },
        ],
        &ipa,
    )
    .unwrap();
    super::privacy::validate_exported_ipa(&ipa).expect("valid IPA passes");

    // Release xcarchive dSYM UUID coverage: missing dSYM fails, matching dSYM passes.
    let xca = dir.join("Demo.xcarchive");
    fs::create_dir_all(xca.join("Products/Applications/Demo.app")).unwrap();
    fs::write(xca.join("Products/Applications/Demo.app/Info.plist"), plist).unwrap();
    fs::write(xca.join("Products/Applications/Demo.app/Demo"), &macho).unwrap();
    assert!(super::privacy::verify_archive_dsym_uuids(&xca).is_err());

    fs::create_dir_all(xca.join("dSYMs/Demo.app.dSYM/Contents/Resources/DWARF")).unwrap();
    fs::write(xca.join("dSYMs/Demo.app.dSYM/Contents/Resources/DWARF/Demo"), &macho).unwrap();
    super::privacy::verify_archive_dsym_uuids(&xca).expect("matching dSYM UUID passes");

    // P2 #17: write_install_root_marker must reject invalid schema_version instead of masking it.
    let bad_desc = nativeview_updater::native::InstallRootDescriptor {
        schema_version: 99,
        app_id: "io.example.demo".to_owned(),
        version: "1.0.0".to_owned(),
        executable: "demo".to_owned(),
        lib_dir: None,
        target_kind: nativeview_updater::native::InstallRootTargetKind::LinuxInstallDir,
    };
    assert!(crate::build::package::updater_config::write_install_root_marker(&dir, &bad_desc).is_err());
    let _ = fs::remove_dir_all(&dir);
}
