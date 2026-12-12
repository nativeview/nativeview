use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AndroidShell, NvManifest, WindowsArch};

use super::commands::{
    build_appimagetool_command, build_ios_archive_command, build_ios_export_archive_command,
    build_ios_sim_zip_command, build_macos_dmg_command, build_makeappx_command,
    render_ios_export_options_plist, resolve_ios_companion_mode, stage_linux_appdir,
    IosCompanionPackageMode,
};
use super::plan::format_companion_plan_with_env;
use super::{
    apply_companion_manifest_defaults, resolve_companion_context, resolve_companion_shell,
    run_companion_build, validate_companion_flags, CMAKE_ENABLE_COMPANION_FLAG,
    COMPANION_ANDROID_LIB_FILE, COMPANION_RUNTIME_PACKAGE,
};
use crate::build::android::compose::render_compose_build_gradle;
use crate::build::host_cache::HostShell;
use crate::build::signing::{MapEnv, SigningCliArgs};
use crate::build::target::{AppBuildOptions, BuildTarget, ResolvedBuildPlan};
use crate::cargo_env::AppSelector;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn companion_dir() -> PathBuf {
    repo_root().join("examples/companion")
}

#[test]
fn companion_manifest_loads_and_emits_all_5_os_deep_links_and_permissions() {
    let manifest_path = companion_dir().join("nativeview.toml");
    assert!(manifest_path.is_file(), "missing {}", manifest_path.display());

    let manifest = NvManifest::load_file(&manifest_path).expect("examples/companion/nativeview.toml parses");
    let info = nativeview_cli::manifest::ManifestAppInfo::new(
        "nativeview-companion",
        "0.1.0",
        "nv_companion",
    );

    assert_eq!(manifest.resolved_id(&info), "org.nativeview.companion");
    assert_eq!(manifest.resolved_name(&info), "Native View Companion");
    assert_eq!(manifest.resolved_executable(&info), "NativeViewCompanion");
    assert_eq!(manifest.app.icon.as_deref(), Some("assets/mark.svg"));
    assert!(companion_dir().join("assets/mark.svg").is_file());
    assert!(manifest.app.splash.is_some());
    assert_eq!(manifest.android.resolved_abis(), vec!["arm64-v8a", "x86_64"]);

    // 1. Apple macOS & iOS Info.plist: CFBundleURLSchemes = ["nv"] + camera/mic descriptions.
    let mac_plist = manifest.emit_macos_info_plist(&info, None);
    assert!(mac_plist.contains("<key>CFBundleURLSchemes</key>"));
    assert!(mac_plist.contains("<string>nv</string>"));
    assert!(mac_plist.contains("<key>NSCameraUsageDescription</key>"));
    assert!(mac_plist.contains("<key>NSMicrophoneUsageDescription</key>"));
    assert!(mac_plist.contains("<key>NSLocalNetworkUsageDescription</key>"));

    let ios_plist = manifest.emit_ios_info_plist(&info);
    assert!(ios_plist.contains("<key>CFBundleURLSchemes</key>"));
    assert!(ios_plist.contains("<string>nv</string>"));
    assert!(ios_plist.contains("<key>NSCameraUsageDescription</key>"));
    assert!(ios_plist.contains("<key>NSMicrophoneUsageDescription</key>"));

    // 2. Apple entitlements: Associated Domains applinks:nativeview.org on both macOS and iOS.
    let mac_ent = manifest.emit_apple_entitlements_plist().expect("mac entitlements");
    assert!(mac_ent.contains("<key>com.apple.developer.associated-domains</key>"));
    assert!(mac_ent.contains("<string>applinks:nativeview.org</string>"));

    let ios_ent = manifest.emit_ios_entitlements_plist().expect("ios entitlements");
    assert!(ios_ent.contains("<key>com.apple.developer.associated-domains</key>"));
    assert!(ios_ent.contains("<string>applinks:nativeview.org</string>"));

    // 3. Android AndroidManifest.xml: nv:// scheme + autoVerify="true" https://nativeview.org App Link
    //    + CAMERA, RECORD_AUDIO, POST_NOTIFICATIONS permissions.
    let android_xml = manifest.emit_android_manifest_xml_for(&info, AndroidShell::Compose);
    assert!(android_xml.contains("android:scheme=\"nv\""));
    assert!(android_xml.contains("android:autoVerify=\"true\""));
    assert!(android_xml.contains("android:scheme=\"https\" android:host=\"nativeview.org\""));
    assert!(android_xml.contains("android.permission.CAMERA"));
    assert!(android_xml.contains("android.permission.RECORD_AUDIO"));
    assert!(android_xml.contains("android.permission.POST_NOTIFICATIONS"));
    let parsed_android = roxmltree::Document::parse(&android_xml).expect("valid AndroidManifest.xml");
    assert_eq!(parsed_android.root_element().tag_name().name(), "manifest");

    // Multi-ABI Compose Gradle file.
    let gradle = render_compose_build_gradle("org.nativeview.companion", &manifest, &info, true);
    assert!(gradle.contains("abiFilters += listOf(\"arm64-v8a\", \"x86_64\")"));

    // 4. Windows Package.appxmanifest: uap:Protocol Name="nv" + webcam/microphone capabilities.
    let appx = manifest.emit_windows_appxmanifest(&info, "NativeViewCompanion.exe", WindowsArch::X64);
    assert!(appx.contains("<uap:Extension Category=\"windows.protocol\">"));
    assert!(appx.contains("<uap:Protocol Name=\"nv\">"));
    assert!(appx.contains("<DeviceCapability Name=\"webcam\" />"));
    assert!(appx.contains("<DeviceCapability Name=\"microphone\" />"));
    let parsed_appx = roxmltree::Document::parse(&appx).expect("valid Package.appxmanifest XML");
    assert_eq!(parsed_appx.root_element().tag_name().name(), "Package");

    // 5. Linux .desktop: MimeType=x-scheme-handler/nv; + %u Exec arg.
    let desktop = manifest.emit_linux_desktop_entry(&info, "NativeViewCompanion", "org.nativeview.companion");
    assert!(desktop.contains("Name=Native View Companion\n"));
    assert!(desktop.contains("Exec=NativeViewCompanion %u\n"));
    assert!(desktop.contains("MimeType=x-scheme-handler/nv;\n"));
    assert!(desktop.contains("StartupWMClass=org.nativeview.companion\n"));
}

#[test]
fn companion_defaults_fill_missing_deep_links_and_abis() {
    let bare = NvManifest::default();
    let hydrated = apply_companion_manifest_defaults(&bare);
    assert!(hydrated.apple.url_schemes.contains(&"nv".to_owned()));
    assert!(hydrated.android.url_schemes.contains(&"nv".to_owned()));
    assert!(hydrated.windows.url_schemes.contains(&"nv".to_owned()));
    assert!(hydrated.linux.url_schemes.contains(&"nv".to_owned()));
    assert!(hydrated.emit_ios_entitlements_plist().unwrap().contains("applinks:nativeview.org"));
    assert!(hydrated.android.app_links.iter().any(|l| l.host == "nativeview.org" && l.auto_verify));
    assert_eq!(hydrated.android.resolved_abis(), vec!["arm64-v8a", "x86_64"]);
}

#[test]
fn companion_flag_validation_rejects_non_native_targets_and_conflicts() {
    let base_opts = AppBuildOptions { companion: true, ..Default::default() };
    for bad in [
        BuildTarget::Web,
        BuildTarget::WasmGuest,
        BuildTarget::WebPkg,
        BuildTarget::RnPkg,
        BuildTarget::NitroUiPkg,
    ] {
        assert!(
            validate_companion_flags(bad, None, &base_opts).is_err(),
            "expected --companion to reject {}",
            bad.as_str()
        );
    }

    let pair_opts = AppBuildOptions { companion: true, pair_only: true, ..Default::default() };
    assert!(validate_companion_flags(BuildTarget::Macos, Some(HostShell::Macos), &pair_opts).is_err());

    // Skia / TUI shells are rejected for companion native shells.
    assert!(validate_companion_flags(BuildTarget::Macos, Some(HostShell::Skia), &base_opts).is_err());
    assert!(validate_companion_flags(BuildTarget::Linux, Some(HostShell::Tui), &base_opts).is_err());
    assert!(validate_companion_flags(BuildTarget::Android, Some(HostShell::View), &base_opts).is_err());

    // Valid native shells pass.
    assert!(validate_companion_flags(BuildTarget::Macos, Some(HostShell::Macos), &base_opts).is_ok());
    assert!(validate_companion_flags(BuildTarget::Linux, Some(HostShell::Gtk), &base_opts).is_ok());
    assert!(validate_companion_flags(BuildTarget::Windows, Some(HostShell::Windows), &base_opts).is_ok());
    assert!(validate_companion_flags(BuildTarget::Android, Some(HostShell::Compose), &base_opts).is_ok());
    assert!(validate_companion_flags(BuildTarget::Ios, None, &base_opts).is_ok());
    assert!(validate_companion_flags(BuildTarget::IosSim, None, &base_opts).is_ok());
}

#[test]
fn five_os_companion_dry_run_plans_use_unified_runtime_and_graceful_unsigned_fallbacks() {
    let root = repo_root();
    let selector = AppSelector { app_path: Some(companion_dir()), package: None };
    let (app, sdk, manifest) = resolve_companion_context(&selector, Some(&root), &root)
        .expect("resolve companion context");
    let empty_env = MapEnv::default();

    // 1. macOS (unsigned ad-hoc fallback)
    let mac_plan = ResolvedBuildPlan {
        target: BuildTarget::Macos,
        shell: resolve_companion_shell(BuildTarget::Macos, None, &manifest).unwrap(),
        out_dir: PathBuf::from("/tmp/nv-companion-out/macos"),
        release: true,
        companion: true,
        signing: SigningCliArgs::default(),
    };
    let mac_out =
        format_companion_plan_with_env(&app, &sdk, &manifest, &mac_plan, None, false, &empty_env)
            .expect("macos plan");
    assert!(mac_out.contains(COMPANION_RUNTIME_PACKAGE));
    assert!(mac_out.contains(CMAKE_ENABLE_COMPANION_FLAG));
    assert!(mac_out.contains("hdiutil create"));
    assert!(mac_out.contains("-universal-unsigned.dmg"));
    assert!(mac_out.contains("ad-hoc unsigned fallback"));
    assert!(mac_out.contains("applinks:nativeview.org"));
    assert!(!mac_out.contains("App cdylib"));

    // 2. macOS (Developer ID + notarytool signed path)
    let mac_signed_env = MapEnv::from_pairs(&[
        ("NV_SIGN_APPLE_IDENTITY", "Developer ID Application: Native View"),
        ("NV_SIGN_APPLE_NOTARIZE", "1"),
        ("APPLE_ASC_API_KEY_PATH", "/tmp/AuthKey.p8"),
        ("APPLE_ASC_API_KEY_ID", "KEYID12345"),
        ("APPLE_ASC_API_ISSUER", "00000000-0000-0000-0000-000000000000"),
    ]);
    let mac_signed_out = format_companion_plan_with_env(
        &app,
        &sdk,
        &manifest,
        &mac_plan,
        Some("A1B2C3D4E5"),
        false,
        &mac_signed_env,
    )
    .expect("macos signed plan");
    assert!(mac_signed_out.contains("Developer ID Application: Native View"));
    assert!(mac_signed_out.contains("notarytool submit"));
    assert!(mac_signed_out.contains("stapler staple"));
    assert!(!mac_signed_out.contains("-universal-unsigned.dmg"));

    // 3. iOS (unsigned -> graceful ios-sim .app.zip fallback)
    let ios_plan = ResolvedBuildPlan {
        target: BuildTarget::Ios,
        shell: None,
        out_dir: PathBuf::from("/tmp/nv-companion-out/ios"),
        release: true,
        companion: true,
        signing: SigningCliArgs::default(),
    };
    let ios_fallback_out =
        format_companion_plan_with_env(&app, &sdk, &manifest, &ios_plan, None, false, &empty_env)
            .expect("ios fallback plan");
    assert!(ios_fallback_out.contains("[fallback]"));
    assert!(ios_fallback_out.contains("ios-sim.app.zip"));
    assert!(ios_fallback_out.contains("ditto -c -k"));
    assert!(ios_fallback_out.contains(CMAKE_ENABLE_COMPANION_FLAG));

    // 4. iOS (signed with team -> xcodebuild archive + -exportArchive .ipa)
    let ios_signed_env = MapEnv::from_pairs(&[
        ("NV_SIGN_APPLE_TEAM_ID", "A1B2C3D4E5"),
        ("NV_SIGN_APPLE_IDENTITY", "Apple Distribution: Native View"),
    ]);
    assert_eq!(
        resolve_ios_companion_mode(&manifest, &ios_plan, None, &ios_signed_env).unwrap(),
        IosCompanionPackageMode::SignedIpa {
            team_id: "A1B2C3D4E5".to_owned(),
            export_method: "app-store-connect",
        }
    );
    let ios_signed_out = format_companion_plan_with_env(
        &app,
        &sdk,
        &manifest,
        &ios_plan,
        None,
        false,
        &ios_signed_env,
    )
    .expect("ios signed plan");
    assert!(ios_signed_out.contains("xcodebuild"));
    assert!(ios_signed_out.contains("archive"));
    assert!(ios_signed_out.contains("-exportArchive"));
    assert!(ios_signed_out.contains(".ipa"));
    assert!(ios_signed_out.contains(CMAKE_ENABLE_COMPANION_FLAG));

    // 5. Android (unsigned -> debug-signed multi-ABI .apk fallback)
    let android_plan = ResolvedBuildPlan {
        target: BuildTarget::Android,
        shell: Some(HostShell::Compose),
        out_dir: PathBuf::from("/tmp/nv-companion-out/android"),
        release: true,
        companion: true,
        signing: SigningCliArgs::default(),
    };
    let android_fallback_out = format_companion_plan_with_env(
        &app,
        &sdk,
        &manifest,
        &android_plan,
        None,
        false,
        &empty_env,
    )
    .expect("android fallback plan");
    assert!(android_fallback_out.contains(COMPANION_ANDROID_LIB_FILE));
    assert!(android_fallback_out.contains("arm64-v8a, x86_64"));
    assert!(android_fallback_out.contains("aarch64-linux-android"));
    assert!(android_fallback_out.contains("x86_64-linux-android"));
    assert!(android_fallback_out.contains("assembleDebug"));
    assert!(android_fallback_out.contains("debug-signed multi-ABI .apk fallback"));
    assert!(android_fallback_out.contains("https://nativeview.org (autoVerify=true)"));

    // 6. Android (signed keystore -> assembleRelease + bundleRelease .apk + .aab)
    let android_signed_env = MapEnv::from_pairs(&[
        ("NV_SIGN_ANDROID_KEYSTORE", "/tmp/release.jks"),
        ("ANDROID_KEY_ALIAS", "companion"),
        ("ANDROID_KEYSTORE_PASSWORD", "super-secret-store"),
        ("ANDROID_KEY_PASSWORD", "super-secret-key"),
    ]);
    let android_signed_out = format_companion_plan_with_env(
        &app,
        &sdk,
        &manifest,
        &android_plan,
        None,
        false,
        &android_signed_env,
    )
    .expect("android signed plan");
    assert!(android_signed_out.contains("assembleRelease bundleRelease"));
    assert!(android_signed_out.contains(".aab"));
    assert!(!android_signed_out.contains("super-secret-store"));
    assert!(!android_signed_out.contains("super-secret-key"));

    // 7. Windows (unsigned fallback -> MakeAppx + portable .zip)
    let win_plan = ResolvedBuildPlan {
        target: BuildTarget::Windows,
        shell: Some(HostShell::Windows),
        out_dir: PathBuf::from("/tmp/nv-companion-out/windows"),
        release: true,
        companion: true,
        signing: SigningCliArgs::default(),
    };
    let win_fallback_out =
        format_companion_plan_with_env(&app, &sdk, &manifest, &win_plan, None, false, &empty_env)
            .expect("windows fallback plan");
    assert!(win_fallback_out.contains(CMAKE_ENABLE_COMPANION_FLAG));
    assert!(win_fallback_out.contains("MakeAppx pack"));
    assert!(win_fallback_out.contains("-x64-unsigned.msix"));
    assert!(win_fallback_out.contains("-x64-portable.zip"));
    assert!(win_fallback_out.contains("uap:Protocol Name=\"nv\""));
    assert!(win_fallback_out.contains("unsigned .msix + portable .zip fallback"));

    // 8. Windows (signed PFX -> signtool + timestamp, redacted secret)
    let win_signed_env = MapEnv::from_pairs(&[
        ("NV_SIGN_WINDOWS_PFX", "/tmp/cert.pfx"),
        ("WINDOWS_SIGN_PFX_PASSWORD", "pfx-secret-value"),
    ]);
    let win_signed_out = format_companion_plan_with_env(
        &app,
        &sdk,
        &manifest,
        &win_plan,
        None,
        false,
        &win_signed_env,
    )
    .expect("windows signed plan");
    assert!(win_signed_out.contains("-x64.msix"));
    assert!(!win_signed_out.contains("-x64-unsigned.msix"));
    assert!(!win_signed_out.contains("pfx-secret-value"));

    // 9. Linux (unsigned fallback -> AppDir + appimagetool + .desktop MimeType)
    let linux_plan = ResolvedBuildPlan {
        target: BuildTarget::Linux,
        shell: Some(HostShell::Gtk),
        out_dir: PathBuf::from("/tmp/nv-companion-out/linux"),
        release: true,
        companion: true,
        signing: SigningCliArgs::default(),
    };
    let linux_fallback_out = format_companion_plan_with_env(
        &app,
        &sdk,
        &manifest,
        &linux_plan,
        None,
        false,
        &empty_env,
    )
    .expect("linux fallback plan");
    assert!(linux_fallback_out.contains(CMAKE_ENABLE_COMPANION_FLAG));
    assert!(linux_fallback_out.contains("MimeType=x-scheme-handler/nv;"));
    assert!(linux_fallback_out.contains("appimagetool"));
    assert!(linux_fallback_out.contains(".AppImage"));
    assert!(linux_fallback_out.contains("unsigned .AppImage fallback"));

    // 10. Linux (GPG signed -> gpg --detach-sign --armor)
    let linux_signed_env = MapEnv::from_pairs(&[
        ("NV_SIGN_LINUX_GPG_KEY", "ABCDEF0123456789"),
        ("GPG_PASSPHRASE", "gpg-secret-pass"),
    ]);
    let linux_signed_out = format_companion_plan_with_env(
        &app,
        &sdk,
        &manifest,
        &linux_plan,
        None,
        false,
        &linux_signed_env,
    )
    .expect("linux signed plan");
    assert!(linux_signed_out.contains("--detach-sign --armor"));
    assert!(linux_signed_out.contains("ABCDEF0123456789"));
    assert!(!linux_signed_out.contains("gpg-secret-pass"));
}

#[test]
fn run_companion_build_dry_run_end_to_end_across_all_targets() {
    let root = repo_root();
    for target in ["macos", "ios", "ios-sim", "android", "windows", "linux"] {
        let out = run_companion_build(
            AppBuildOptions {
                app_path: Some(companion_dir()),
                target: Some(target.to_owned()),
                release: true,
                dry_run: true,
                companion: true,
                sdk_root: Some(root.clone()),
                ..Default::default()
            },
            &root,
        )
        .unwrap_or_else(|e| panic!("companion dry-run failed for {target}: {e}"));
        assert!(out.contains("Native View Engine — Companion Build Plan"), "{target}:\n{out}");
        assert!(out.contains("org.nativeview.companion"), "{target}:\n{out}");
    }
}

#[test]
fn linux_appdir_staging_and_packaging_command_builders() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let fake_bin = tmp.path().join("nv_gtk_shell");
    fs::write(&fake_bin, b"#!/bin/sh\nexit 0\n").unwrap();

    let manifest = NvManifest::load_file(&companion_dir().join("nativeview.toml")).unwrap();
    let info = nativeview_cli::manifest::ManifestAppInfo::new(
        "nativeview-companion",
        "0.1.0",
        "nv_companion",
    );
    let appdir = tmp.path().join("NativeViewCompanion.AppDir");
    let staged = stage_linux_appdir(&appdir, &companion_dir(), &manifest, &info, &fake_bin)
        .expect("stage linux appdir");

    assert!(staged.binary_path.is_file());
    assert!(staged.apprun_path.is_file());
    assert!(staged.desktop_path.is_file());
    assert!(staged.root_desktop_path.is_file());
    assert!(staged.icon_path.is_file());
    assert!(appdir.join("org.nativeview.companion.png").is_file());

    let desktop = fs::read_to_string(&staged.desktop_path).unwrap();
    assert!(desktop.contains("MimeType=x-scheme-handler/nv;"));
    assert!(desktop.contains("Exec=NativeViewCompanion %u"));
    let apprun = fs::read_to_string(&staged.apprun_path).unwrap();
    assert!(apprun.contains("exec \"$HERE/usr/bin/NativeViewCompanion\" \"$@\""));

    // ExportOptions.plist & command builders
    let plist = render_ios_export_options_plist(
        "A1B2C3D4E5",
        "org.nativeview.companion",
        "app-store-connect",
        Some("Companion Dist"),
    );
    assert!(plist.contains("<string>app-store-connect</string>"));
    assert!(plist.contains("<key>org.nativeview.companion</key>"));
    assert!(plist.contains("<string>Companion Dist</string>"));

    assert_eq!(
        build_macos_dmg_command(Path::new("/s"), "Native View Companion", Path::new("/o.dmg"))
            .format_redacted(),
        "hdiutil create -volname Native View Companion -srcfolder /s -ov -format UDZO /o.dmg"
    );
    assert!(
        build_ios_archive_command(
            Path::new("/a.xcodeproj"),
            "NativeViewCompanion",
            Path::new("/a.xcarchive"),
            "A1B2C3D4E5"
        )
        .format_redacted()
        .contains("archive")
    );
    assert!(
        build_ios_export_archive_command(
            Path::new("/a.xcarchive"),
            Path::new("/ExportOptions.plist"),
            Path::new("/out")
        )
        .format_redacted()
        .contains("-exportArchive")
    );
    assert!(build_ios_sim_zip_command(Path::new("/a.app"), Path::new("/a.zip")).format_redacted().contains("ditto"));
    assert_eq!(
        build_makeappx_command(Path::new("/stage"), Path::new("/out.msix")).format_redacted(),
        "MakeAppx pack /d /stage /p /out.msix /o"
    );
    assert_eq!(
        build_appimagetool_command(Path::new("/a.AppDir"), Path::new("/a.AppImage")).format_redacted(),
        "appimagetool /a.AppDir /a.AppImage"
    );
}

#[test]
fn android_companion_compose_synthesis_and_jni_cmake_args() {
    use super::android::{android_companion_jni_cmake_args, synthesize_companion_compose_project};
    use crate::build::android::tools::NinjaLocation;

    let tmp = tempfile::tempdir().expect("tempdir");
    let manifest = NvManifest::load_file(&companion_dir().join("nativeview.toml")).unwrap();
    let info = nativeview_cli::manifest::ManifestAppInfo::new(
        "nativeview-companion",
        "0.1.0",
        "nv_companion",
    );
    let proj_dir = tmp.path().join("android-companion");
    let proj = synthesize_companion_compose_project(
        &proj_dir,
        &companion_dir(),
        &repo_root(),
        Path::new("/opt/android-sdk"),
        &manifest,
        &info,
        true,
    )
    .expect("synthesize companion compose project");

    let settings = fs::read_to_string(&proj.settings_gradle).unwrap();
    assert!(settings.contains("packages/framework/companion/android"));
    assert!(settings.contains("nativeview-companion-android"));
    assert!(settings.contains("packages/modules/camera/android"));
    assert!(settings.contains("packages/modules/media-picker/android"));
    assert!(settings.contains("packages/modules/notifications/android"));

    let build_kts = fs::read_to_string(&proj.build_gradle).unwrap();
    assert!(build_kts.contains("io.github.nativeview:nativeview-companion-android"));
    assert!(build_kts.contains("\"arm64-v8a\", \"x86_64\""));

    let main_kt = fs::read_to_string(&proj.main_activity_kt).unwrap();
    assert!(main_kt.contains("class MainActivity : NvCompanionActivity()"));
    assert!(main_kt.contains("override fun defaultAllowLocalDev(): Boolean = false"));

    let xml = fs::read_to_string(&proj.manifest_xml).unwrap();
    assert!(xml.contains("android:scheme=\"nv\""));
    assert!(xml.contains("android:autoVerify=\"true\""));

    let args = android_companion_jni_cmake_args(
        Path::new("/sdk/packages/core/host-java/jni"),
        Path::new("/cache/x86_64"),
        Path::new("/ndk/build/cmake/android.toolchain.cmake"),
        "x86_64",
        24,
        true,
        Path::new("/target/x86_64-linux-android/release/libnv_companion_android.so"),
        Path::new("/target/x86_64-linux-android/release/libnativeview_image.so"),
        &NinjaLocation::OnPath,
    );
    assert!(args.iter().any(|a| a == "-DANDROID_ABI=x86_64"));
    assert!(args.iter().any(|a| a == "-DNV_ENABLE_COMPANION=ON"));
    assert!(args.iter().any(|a| a.contains("libnv_companion_android.so")));
    assert!(args.iter().any(|a| a.contains("libnativeview_image.so")));
}
