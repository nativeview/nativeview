//! Focused regression tests for Wave 2 Pass 2 packaging-policy fixes:
//! - Android `versionCode` bijective derivation, collision & Play Store upper-bound rejection (P1 #7).
//! - Companion release Gradle synthesis staging `proguard-rules.pro` & no debug fallback (P1 #3).
//! - Platform-first permission pruning when a linked module restricts platforms (P1 #6).
//! - Bare `-keep class Foo` class-only negative R8 verification (P2 #1).
//! - Multi-module AAB (`<feature>/lib/<abi>/*.so`) + corrupt central directory rejection (P2 #4).
//! - Release `.xcarchive` framework + distinct App Clip dSYM staging and UUID verification (P1 #4).

use std::fs;

use nativeview_cli::manifest::{
    ManifestAppInfo, ModulePermission, NvManifest, PermissionPlatforms, MAX_ANDROID_VERSION_CODE,
};

use super::elf_align::{verify_android_archive_16kb, ANDROID_16KB_PAGE_SIZE};
use super::permissions::prune_unreachable_permissions;
use super::privacy::{
    reconcile_framework_dsym_dirs, stage_framework_dsyms_into_xcarchive, verify_archive_dsym_uuids,
};
use super::r8_rules::{parse_keep_rules, verify_keep_rules_cover, RequiredJniKeep};
use crate::build::companion::android::synthesize_companion_compose_project;
use crate::build::package::zip::{write_zip_entries, ZipCompression, ZipEntryInput};
use crate::cargo_env::find_workspace_root;

fn synth_elf64_16k(align: u64) -> Vec<u8> {
    let mut buf = vec![0u8; 64 + 56];
    buf[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    buf[4] = 2;
    buf[5] = 1;
    buf[6] = 1;
    buf[32..40].copy_from_slice(&64u64.to_le_bytes());
    buf[54..56].copy_from_slice(&56u16.to_le_bytes());
    buf[56..58].copy_from_slice(&1u16.to_le_bytes());
    buf[64..68].copy_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    buf[64 + 48..64 + 56].copy_from_slice(&align.to_le_bytes());
    buf
}

fn synth_macho_uuid(uuid: [u8; 16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(56);
    out.extend_from_slice(&0xFEED_FACFu32.to_le_bytes());
    out.extend_from_slice(&0x0100_000Cu32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&24u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0x1Bu32.to_le_bytes()); // LC_UUID
    out.extend_from_slice(&24u32.to_le_bytes());
    out.extend_from_slice(&uuid);
    out
}

#[test]
fn android_version_code_rejects_collisions_zero_and_play_upper_bound() {
    let base = NvManifest::default();
    assert_eq!(
        base.resolved_android_version_code(&ManifestAppInfo::new("a", "1.2.3", "a")).unwrap(),
        10203
    );
    assert_eq!(
        base.resolved_android_version_code(&ManifestAppInfo::new("a", "0.0.1", "a")).unwrap(),
        1
    );
    for bad_ver in [
        "0.0.0",
        "1.2.100",
        "1.100.0",
        "1.2",
        "abc",
        "300000.0.0",
        "1.2.3-alpha.1",
        "1.2.3-beta.1",
        "1.2.3+2026",
    ] {
        let err = base
            .resolved_android_version_code(&ManifestAppInfo::new("a", bad_ver, "a"))
            .expect_err(&format!("expected error for version '{bad_ver}'"));
        assert!(err.to_string().contains("android.version_code"), "{bad_ver}: {err}");
    }
    let prerelease_ok = NvManifest::parse_toml("[android]\nversion_code = 10204\n").unwrap();
    assert_eq!(
        prerelease_ok
            .resolved_android_version_code(&ManifestAppInfo::new("a", "1.2.3-beta.1", "a"))
            .unwrap(),
        10204
    );

    // Play Store upper bound (`2_100_000_000`) enforced during parsing and resolution.
    let ok_max = NvManifest::parse_toml(&format!(
        "[android]\nversion_code = {MAX_ANDROID_VERSION_CODE}\n"
    ))
    .expect("exact Play Store max must parse");
    assert_eq!(
        ok_max.resolved_android_version_code(&ManifestAppInfo::new("a", "0.0.0", "a")).unwrap(),
        MAX_ANDROID_VERSION_CODE
    );
    assert!(NvManifest::parse_toml("[android]\nversion_code = 0\n").is_err());
    assert!(NvManifest::parse_toml("[android]\nversion_code = 2100000001\n").is_err());
}

#[test]
fn companion_release_project_stages_proguard_rules_and_unsigned_debug_support() {
    let root = find_workspace_root();
    let tmp = tempfile::tempdir().unwrap();
    let proj_dir = tmp.path().join("companion-proj");
    let manifest = NvManifest::parse_toml(
        "[app]\nname = \"Companion\"\nid = \"org.nativeview.companion\"\n[android]\nversion_code = 77\n",
    )
    .unwrap();
    let info = ManifestAppInfo::new("companion", "1.0.0", "companion");
    let proj = synthesize_companion_compose_project(
        &proj_dir,
        tmp.path(),
        &root,
        tmp.path(),
        &manifest,
        &info,
        true,
    )
    .expect("synthesize companion release project");
    assert!(proj.project_dir.join("proguard-rules.pro").is_file());
    let gradle = fs::read_to_string(&proj.build_gradle).unwrap();
    assert!(gradle.contains("versionCode = 77"));
    assert!(gradle.contains("isMinifyEnabled = true"));
    assert!(gradle.contains("NV_GRADLE_DISABLE_SIGNING"));
    assert!(!gradle.contains("signingConfigs.getByName(\"debug\")"));
}

#[test]
fn platform_scoped_module_permissions_take_precedence_over_module_name_fallback() {
    // `media-picker` is linked AND declares `camera = ["apple"]` only -> Apple keeps camera,
    // Android MUST prune `android.permission.CAMERA`!
    let manifest = NvManifest::parse_toml("[permissions]\ncamera = true\n").unwrap();
    let linked = vec!["media-picker".to_owned()];
    let mod_perms = vec![ModulePermission {
        key: "camera".to_owned(),
        platforms: PermissionPlatforms::APPLE,
    }];
    let (pruned, _) = prune_unreachable_permissions(&manifest, &linked, &mod_perms, false);
    assert!(pruned.apple.usage_descriptions.contains_key("NSCameraUsageDescription"));
    assert!(!pruned.android.permissions.iter().any(|p| p.name == "android.permission.CAMERA"));
}

#[test]
fn r8_bare_keep_class_without_members_fails_member_and_native_checks() {
    let bare = parse_keep_rules("-keep class io.github.nativeview.host.ParagraphView\n");
    let reflect_req = RequiredJniKeep {
        class_name: "io.github.nativeview.host.ParagraphView".to_owned(),
        reason: "JNI FindClass reflection",
        needs_all_members: true,
    };
    let native_req = RequiredJniKeep {
        class_name: "io.github.nativeview.host.ParagraphView".to_owned(),
        reason: "JNI native entrypoint",
        needs_all_members: false,
    };
    assert!(verify_keep_rules_cover(&bare, &[reflect_req], "bare-reflect").is_err());
    assert!(verify_keep_rules_cover(&bare, &[native_req], "bare-native").is_err());
}

#[test]
fn aab_16kb_check_covers_dynamic_feature_modules_and_rejects_corrupt_zip() {
    let tmp = tempfile::tempdir().unwrap();
    let aab = tmp.path().join("feature.aab");
    write_zip_entries(
        &[
            ZipEntryInput {
                path: "base/lib/arm64-v8a/libnv_app.so".to_owned(),
                data: synth_elf64_16k(ANDROID_16KB_PAGE_SIZE),
                unix_mode: 0o100_644,
                compression: ZipCompression::Deflate,
            },
            ZipEntryInput {
                path: "camera_feature/lib/arm64-v8a/libbad4k.so".to_owned(),
                data: synth_elf64_16k(4096),
                unix_mode: 0o100_644,
                compression: ZipCompression::Deflate,
            },
        ],
        &aab,
    )
    .unwrap();
    let err = verify_android_archive_16kb(&aab, true)
        .expect_err("dynamic feature module 4K .so inside AAB must fail");
    assert!(err.contains("camera_feature/lib/arm64-v8a/libbad4k.so"), "{err}");

    // Truncated / corrupt central directory is rejected cleanly.
    let corrupt = tmp.path().join("corrupt.apk");
    let mut raw = fs::read(&aab).unwrap();
    let len = raw.len();
    raw[len - 10] ^= 0xFF; // corrupt cd_size in EOCD
    fs::write(&corrupt, raw).unwrap();
    assert!(verify_android_archive_16kb(&corrupt, false).is_err());
}

/// A debug library of a larger app has some hundred megabytes. The check reads all of it, but keeps only its head.
#[test]
fn android_16kb_check_needs_only_the_head_of_a_library() {
    let tmp = tempfile::tempdir().unwrap();
    let pack = |align: u64, compression: ZipCompression| {
        let mut data = synth_elf64_16k(align);
        data.resize(1024 * 1024, 7);
        let apk = tmp.path().join("debug.aab");
        let path = "base/lib/arm64-v8a/libnv_app.so".to_owned();
        write_zip_entries(&[ZipEntryInput { path, data, unix_mode: 0o100_644, compression }], &apk).unwrap();
        verify_android_archive_16kb(&apk, true)
    };
    for compression in [ZipCompression::Store, ZipCompression::Deflate] {
        pack(ANDROID_16KB_PAGE_SIZE, compression).expect("a library that is larger than its head passes");
    }
    assert!(pack(4096, ZipCompression::Deflate).unwrap_err().contains("p_align=4096"));
}

#[test]
fn stages_main_and_distinct_clip_framework_dsyms_into_release_xcarchive() {
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("out");
    let xca = out_dir.join("Demo.xcarchive");

    let app_bin = synth_macho_uuid([0xAA; 16]);
    let main_fw_bin = synth_macho_uuid([0xBB; 16]);
    let clip_bin = synth_macho_uuid([0xCC; 16]);
    let clip_fw_bin = synth_macho_uuid([0xDD; 16]);

    // Pre-generated framework dSYMs live outside `Frameworks/` and `ClipFrameworks/` so framework
    // reconciliation never deletes them before release `.xcarchive` staging.
    fs::create_dir_all(out_dir.join("Frameworks/NvApp.framework")).unwrap();
    fs::create_dir_all(out_dir.join("ClipFrameworks/NvApp.framework")).unwrap();
    fs::create_dir_all(out_dir.join("FrameworkDSYMs/NvApp.framework.dSYM/Contents/Resources/DWARF")).unwrap();
    fs::write(out_dir.join("FrameworkDSYMs/NvApp.framework.dSYM/Contents/Resources/DWARF/NvApp"), &main_fw_bin).unwrap();
    fs::create_dir_all(out_dir.join("ClipFrameworkDSYMs/NvApp.framework.dSYM/Contents/Resources/DWARF")).unwrap();
    fs::write(out_dir.join("ClipFrameworkDSYMs/NvApp.framework.dSYM/Contents/Resources/DWARF/NvApp"), &clip_fw_bin).unwrap();

    // Run full framework directory reconciliation (matching `ios_device/mod.rs`) before staging.
    crate::build::apple::ios_device::reconcile_ios_framework_dir(&out_dir.join("Frameworks"), &[], true).unwrap();
    crate::build::apple::ios_device::reconcile_ios_framework_dir(&out_dir.join("ClipFrameworks"), &[], true).unwrap();
    assert!(out_dir.join("FrameworkDSYMs/NvApp.framework.dSYM").is_dir());
    assert!(out_dir.join("ClipFrameworkDSYMs/NvApp.framework.dSYM").is_dir());

    // Archived main app + embedded App Clip + Xcode-generated app/clip dSYMs (without NvApp dSYMs yet).
    let app = xca.join("Products/Applications/Demo.app");
    fs::create_dir_all(app.join("Frameworks/NvApp.framework")).unwrap();
    fs::write(app.join("Info.plist"), "<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>").unwrap();
    fs::write(app.join("Demo"), &app_bin).unwrap();
    fs::write(app.join("Frameworks/NvApp.framework/NvApp"), &main_fw_bin).unwrap();

    let clip = app.join("AppClips/DemoClip.app");
    fs::create_dir_all(clip.join("Frameworks/NvApp.framework")).unwrap();
    fs::write(clip.join("Info.plist"), "<plist><dict><key>CFBundleExecutable</key><string>DemoClip</string></dict></plist>").unwrap();
    fs::write(clip.join("DemoClip"), &clip_bin).unwrap();
    fs::write(clip.join("Frameworks/NvApp.framework/NvApp"), &clip_fw_bin).unwrap();

    fs::create_dir_all(xca.join("dSYMs/Demo.app.dSYM/Contents/Resources/DWARF")).unwrap();
    fs::write(xca.join("dSYMs/Demo.app.dSYM/Contents/Resources/DWARF/Demo"), &app_bin).unwrap();
    fs::create_dir_all(xca.join("dSYMs/DemoClip.app.dSYM/Contents/Resources/DWARF")).unwrap();
    fs::write(xca.join("dSYMs/DemoClip.app.dSYM/Contents/Resources/DWARF/DemoClip"), &clip_bin).unwrap();

    // Before staging framework dSYMs, UUID verification fails.
    assert!(verify_archive_dsym_uuids(&xca).is_err());

    // After staging main + distinct Clip framework dSYMs, all 4 UUIDs pass without colliding.
    stage_framework_dsyms_into_xcarchive(&out_dir, &xca).unwrap();
    assert!(xca.join("dSYMs/NvApp.framework.dSYM").is_dir());
    assert!(xca.join("dSYMs/NvAppClip.framework.dSYM").is_dir());
    verify_archive_dsym_uuids(&xca).expect("all main + clip + framework dSYM UUIDs covered");
}

#[test]
fn clip_only_module_permission_lowers_default_purpose_string_and_preserves_dwarf_flags() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("nativeview.toml"), "[app]\nname = \"ClipApp\"\n").unwrap();
    let clip_perms = vec![ModulePermission {
        key: "camera".to_owned(),
        platforms: PermissionPlatforms::APPLE,
    }];
    let lowered = NvManifest::load_for_app(tmp.path(), &clip_perms).expect("lower clip manifest");
    let clip_mods = vec!["camera".to_owned()];
    let (pruned, _) = prune_unreachable_permissions(&lowered, &clip_mods, &clip_perms, false);
    assert!(pruned.apple.usage_descriptions.contains_key("NSCameraUsageDescription"));
    super::permissions::verify_apple_purpose_strings(&pruned, &clip_mods, &clip_perms)
        .expect("Clip-only camera permission must receive default purpose string");

    // Release dynamic framework & App Clip rustc args preserve DWARF for dsymutil.
    let main_args = crate::build::export_pkg::native_libs::ios_dynamic_framework_rustc_args("NvApp", true);
    assert!(main_args.contains(&"debuginfo=2".to_owned()) && main_args.contains(&"strip=none".to_owned()));
    let clip_args = crate::build::apple::ios_device::ios_device_app_clip_rustc_args(
        "NvApp",
        &nativeview_cli::manifest::AppleAppClipSection::default(),
        true,
    );
    assert!(clip_args.contains(&"debuginfo=2".to_owned()) && clip_args.contains(&"strip=none".to_owned()));
    assert!(!clip_args.contains(&"strip=symbols".to_owned()));
}

#[test]
fn stale_framework_dsyms_are_reconciled_on_dynamic_to_static_and_clip_removal() {
    let tmp = tempfile::tempdir().unwrap();
    let out_dir = tmp.path().join("out");
    let main_fw_bin = synth_macho_uuid([0x11; 16]);
    let clip_fw_bin = synth_macho_uuid([0x22; 16]);
    let app_bin = synth_macho_uuid([0x33; 16]);
    let clip_bin = synth_macho_uuid([0x44; 16]);

    // Seed stale dSYMs from an earlier dynamic build with a distinct App Clip.
    let seed_stale = || {
        fs::create_dir_all(out_dir.join("FrameworkDSYMs/NvApp.framework.dSYM/Contents/Resources/DWARF")).unwrap();
        fs::write(out_dir.join("FrameworkDSYMs/NvApp.framework.dSYM/Contents/Resources/DWARF/NvApp"), &main_fw_bin).unwrap();
        fs::create_dir_all(out_dir.join("ClipFrameworkDSYMs/NvApp.framework.dSYM/Contents/Resources/DWARF")).unwrap();
        fs::write(out_dir.join("ClipFrameworkDSYMs/NvApp.framework.dSYM/Contents/Resources/DWARF/NvApp"), &clip_fw_bin).unwrap();
    };

    // 1. Dynamic -> static transition: static archive has no `Frameworks/NvApp.framework/NvApp`.
    seed_stale();
    let static_xca = out_dir.join("Static.xcarchive");
    let static_app = static_xca.join("Products/Applications/Demo.app");
    fs::create_dir_all(&static_app).unwrap();
    fs::write(static_app.join("Info.plist"), "<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>").unwrap();
    fs::write(static_app.join("Demo"), &app_bin).unwrap();
    fs::create_dir_all(static_xca.join("dSYMs/Demo.app.dSYM/Contents/Resources/DWARF")).unwrap();
    fs::write(static_xca.join("dSYMs/Demo.app.dSYM/Contents/Resources/DWARF/Demo"), &app_bin).unwrap();
    // Even before dir cleanup, stage_framework_dsyms_into_xcarchive refuses to stage unused dSYMs.
    stage_framework_dsyms_into_xcarchive(&out_dir, &static_xca).unwrap();
    assert!(!static_xca.join("dSYMs/NvApp.framework.dSYM").exists());
    assert!(!static_xca.join("dSYMs/NvAppClip.framework.dSYM").exists());
    // Directory reconciliation removes both stale dSYM directories on disk.
    reconcile_framework_dsym_dirs(&out_dir, false, false).unwrap();
    assert!(!out_dir.join("FrameworkDSYMs").exists());
    assert!(!out_dir.join("ClipFrameworkDSYMs").exists());
    verify_archive_dsym_uuids(&static_xca).expect("static archive passes UUID check");

    // 2. Distinct Clip -> shared Clip (same NvApp UUID as main) or no Clip: stale Clip dSYM must not stage.
    seed_stale();
    let shared_xca = out_dir.join("SharedClip.xcarchive");
    let main_app = shared_xca.join("Products/Applications/Demo.app");
    fs::create_dir_all(main_app.join("Frameworks/NvApp.framework")).unwrap();
    fs::write(main_app.join("Info.plist"), "<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>").unwrap();
    fs::write(main_app.join("Demo"), &app_bin).unwrap();
    fs::write(main_app.join("Frameworks/NvApp.framework/NvApp"), &main_fw_bin).unwrap();
    let shared_clip = main_app.join("AppClips/DemoClip.app");
    fs::create_dir_all(shared_clip.join("Frameworks/NvApp.framework")).unwrap();
    fs::write(shared_clip.join("Info.plist"), "<plist><dict><key>CFBundleExecutable</key><string>DemoClip</string></dict></plist>").unwrap();
    fs::write(shared_clip.join("DemoClip"), &clip_bin).unwrap();
    fs::write(shared_clip.join("Frameworks/NvApp.framework/NvApp"), &main_fw_bin).unwrap();
    fs::create_dir_all(shared_xca.join("dSYMs/Demo.app.dSYM/Contents/Resources/DWARF")).unwrap();
    fs::write(shared_xca.join("dSYMs/Demo.app.dSYM/Contents/Resources/DWARF/Demo"), &app_bin).unwrap();
    fs::create_dir_all(shared_xca.join("dSYMs/DemoClip.app.dSYM/Contents/Resources/DWARF")).unwrap();
    fs::write(shared_xca.join("dSYMs/DemoClip.app.dSYM/Contents/Resources/DWARF/DemoClip"), &clip_bin).unwrap();

    stage_framework_dsyms_into_xcarchive(&out_dir, &shared_xca).unwrap();
    assert!(shared_xca.join("dSYMs/NvApp.framework.dSYM").is_dir());
    assert!(!shared_xca.join("dSYMs/NvAppClip.framework.dSYM").exists());
    verify_archive_dsym_uuids(&shared_xca).expect("shared-clip archive passes UUID check");

    reconcile_framework_dsym_dirs(&out_dir, true, false).unwrap();
    assert!(out_dir.join("FrameworkDSYMs").is_dir());
    assert!(!out_dir.join("ClipFrameworkDSYMs").exists());

    // 3. Standalone distinct App Clip archive (`Products/Applications/DemoClip.app` at top level):
    //    matches ClipFrameworkDSYMs by UUID and does not stage the unrelated main FrameworkDSYMs.
    seed_stale();
    let standalone_xca = out_dir.join("StandaloneClip.xcarchive");
    let standalone_clip = standalone_xca.join("Products/Applications/DemoClip.app");
    fs::create_dir_all(standalone_clip.join("Frameworks/NvApp.framework")).unwrap();
    fs::write(standalone_clip.join("Info.plist"), "<plist><dict><key>CFBundleExecutable</key><string>DemoClip</string></dict></plist>").unwrap();
    fs::write(standalone_clip.join("DemoClip"), &clip_bin).unwrap();
    fs::write(standalone_clip.join("Frameworks/NvApp.framework/NvApp"), &clip_fw_bin).unwrap();
    fs::create_dir_all(standalone_xca.join("dSYMs/DemoClip.app.dSYM/Contents/Resources/DWARF")).unwrap();
    fs::write(standalone_xca.join("dSYMs/DemoClip.app.dSYM/Contents/Resources/DWARF/DemoClip"), &clip_bin).unwrap();

    stage_framework_dsyms_into_xcarchive(&out_dir, &standalone_xca).unwrap();
    assert!(!standalone_xca.join("dSYMs/NvApp.framework.dSYM").exists());
    assert!(standalone_xca.join("dSYMs/NvAppClip.framework.dSYM").is_dir());
    verify_archive_dsym_uuids(&standalone_xca).expect("standalone distinct App Clip archive passes UUID check");
}
