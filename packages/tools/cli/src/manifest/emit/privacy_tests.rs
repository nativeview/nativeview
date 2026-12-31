//! Unit tests for mobile privacy (`frame0_cache`, `privacy_screen`), Apple iCloud backup
//! exclusion (`exclude_from_backup`), and iOS TestFlight internal-only manifest options.

use crate::manifest::{
    AndroidShell, ManifestAppInfo, ManifestError, NvManifest, PrivacyScreenMode,
    ANDROID_META_PRIVACY_SCREEN, APPLE_PLIST_KEY_DISABLE_FRAME0_CACHE,
    APPLE_PLIST_KEY_PRIVACY_SCREEN, APPLE_PLIST_KEY_STORAGE_EXCLUDE_FROM_BACKUP,
};

fn sample_info() -> ManifestAppInfo {
    ManifestAppInfo::new("privacy-demo", "1.0.0", "privacy_demo")
}

fn all_apple_plists(manifest: &NvManifest, info: &ManifestAppInfo) -> Vec<(&'static str, String)> {
    let mut out = vec![
        ("macos", manifest.emit_macos_info_plist(info, None)),
        ("ios", manifest.emit_ios_info_plist(info)),
        ("ios-sim", manifest.emit_ios_sim_info_plist(info)),
    ];
    if let Some(clip) = manifest.emit_ios_app_clip_info_plist(info) {
        out.push(("ios-clip", clip));
    }
    if let Some(clip_sim) = manifest.emit_ios_app_clip_sim_info_plist(info) {
        out.push(("ios-clip-sim", clip_sim));
    }
    out
}

#[cfg(target_os = "macos")]
fn assert_plutil_lint(label: &str, xml: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(format!("{label}.plist"));
    std::fs::write(&path, xml).expect("write plist");
    let output = std::process::Command::new("plutil")
        .args(["-lint", &path.display().to_string()])
        .output()
        .expect("invoke plutil");
    assert!(
        output.status.success(),
        "plutil -lint failed for {label}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn defaults_preserve_frame0_cache_and_omit_opt_in_privacy_and_backup_keys() {
    let info = sample_info();
    let manifest = NvManifest::parse_toml("[apple.app_clip]\n").expect("default manifest");
    assert!(manifest.app.frame0_cache);
    assert_eq!(manifest.app.privacy_screen, PrivacyScreenMode::Off);
    assert!(!manifest.app.privacy_screen.is_enabled());
    assert!(!manifest.app.exclude_from_backup);
    assert!(!manifest.storage.exclude_from_backup);
    assert!(!manifest.resolved_storage_exclude_from_backup());
    assert!(!manifest.apple.testflight_internal_only);
    assert!(!manifest.package.ios.testflight_internal_only);
    assert!(!manifest.resolved_testflight_internal_only());
    assert_eq!(NvManifest::parse_toml("").expect("empty"), NvManifest::default());

    for (label, xml) in all_apple_plists(&manifest, &info) {
        assert!(!xml.contains(APPLE_PLIST_KEY_DISABLE_FRAME0_CACHE), "{label}");
        assert!(!xml.contains(APPLE_PLIST_KEY_PRIVACY_SCREEN), "{label}");
        assert!(!xml.contains(APPLE_PLIST_KEY_STORAGE_EXCLUDE_FROM_BACKUP), "{label}");
        #[cfg(target_os = "macos")]
        assert_plutil_lint(label, &xml);
    }

    for shell in [AndroidShell::View, AndroidShell::Compose] {
        let xml = manifest.emit_android_manifest_xml_for(&info, shell).expect("android xml");
        assert!(!xml.contains(ANDROID_META_PRIVACY_SCREEN), "{shell:?}");
    }
}

#[test]
fn emits_frame0_disable_privacy_screen_and_backup_exclusion_on_apple_and_android() {
    let info = sample_info();
    let manifest = NvManifest::parse_toml(
        r#"
[app]
frame0_cache = false
privacy_screen = true
exclude_from_backup = true

[apple.app_clip]
"#,
    )
    .expect("privacy manifest");

    assert!(!manifest.app.frame0_cache);
    assert_eq!(manifest.app.privacy_screen, PrivacyScreenMode::Secure);
    assert!(manifest.app.privacy_screen.is_enabled());
    assert!(manifest.app.exclude_from_backup);
    assert!(manifest.resolved_storage_exclude_from_backup());

    for (label, xml) in all_apple_plists(&manifest, &info) {
        assert!(
            xml.contains("<key>NvDisableFrame0Cache</key>\n  <true/>"),
            "{label} missing NvDisableFrame0Cache"
        );
        assert!(
            xml.contains("<key>NvPrivacyScreen</key>\n  <true/>"),
            "{label} missing NvPrivacyScreen"
        );
        assert!(
            xml.contains("<key>NvStorageExcludeFromBackup</key>\n  <true/>"),
            "{label} missing NvStorageExcludeFromBackup"
        );
        #[cfg(target_os = "macos")]
        assert_plutil_lint(label, &xml);
    }

    for shell in [AndroidShell::View, AndroidShell::Compose] {
        let xml = manifest.emit_android_manifest_xml_for(&info, shell).expect("android xml");
        assert!(
            xml.contains("android:name=\"io.github.nativeview.PRIVACY_SCREEN\"")
                && xml.contains("android:value=\"true\""),
            "{shell:?} missing PRIVACY_SCREEN meta-data:\n{xml}"
        );
    }
}

#[test]
fn emits_recents_privacy_screen_mode_for_android_and_apple() {
    let info = sample_info();
    let manifest = NvManifest::parse_toml("[app]\nprivacy_screen = \"recents\"\n")
        .expect("recents privacy_screen");
    assert_eq!(manifest.app.privacy_screen, PrivacyScreenMode::Recents);
    assert!(manifest.app.privacy_screen.is_enabled());

    for (label, xml) in all_apple_plists(&manifest, &info) {
        assert!(
            xml.contains("<key>NvPrivacyScreen</key>\n  <true/>"),
            "{label} missing NvPrivacyScreen"
        );
    }

    for shell in [AndroidShell::View, AndroidShell::Compose] {
        let xml = manifest.emit_android_manifest_xml_for(&info, shell).expect("android xml");
        assert!(
            xml.contains("android:name=\"io.github.nativeview.PRIVACY_SCREEN\"")
                && xml.contains("android:value=\"recents\""),
            "{shell:?} missing recents PRIVACY_SCREEN meta-data:\n{xml}"
        );
    }

    let err = NvManifest::parse_toml("[app]\nprivacy_screen = \"blur\"\n")
        .expect_err("invalid privacy_screen string must fail");
    assert!(matches!(err, ManifestError::InvalidField { field: "app.privacy_screen", .. }));
}

#[test]
fn storage_section_and_testflight_internal_only_aliases_and_contradictions() {
    let info = sample_info();

    let via_storage = NvManifest::parse_toml("[storage]\nexclude_from_backup = true\n")
        .expect("[storage].exclude_from_backup");
    assert!(via_storage.storage.exclude_from_backup);
    assert!(via_storage.resolved_storage_exclude_from_backup());
    let ios_plist = via_storage.emit_ios_info_plist(&info);
    assert!(ios_plist.contains("<key>NvStorageExcludeFromBackup</key>\n  <true/>"));

    let conflict_backup = NvManifest::parse_toml(
        "[app]\nexclude_from_backup = true\n[storage]\nexclude_from_backup = false\n",
    )
    .expect_err("contradictory exclude_from_backup must fail");
    assert!(matches!(
        conflict_backup,
        ManifestError::InvalidField { field: "storage.exclude_from_backup", .. }
    ));

    let via_apple = NvManifest::parse_toml("[apple]\ntestflight_internal_only = true\n")
        .expect("[apple].testflight_internal_only");
    assert!(via_apple.resolved_testflight_internal_only());

    let via_ios = NvManifest::parse_toml("[ios]\ntestflight_internal_only = true\n")
        .expect("[ios].testflight_internal_only");
    assert!(via_ios.resolved_testflight_internal_only());

    let via_pkg_ios = NvManifest::parse_toml("[package.ios]\ntestflight_internal_only = true\n")
        .expect("[package.ios].testflight_internal_only");
    assert!(via_pkg_ios.resolved_testflight_internal_only());

    let conflict_ios = NvManifest::parse_toml(
        "[apple]\ntestflight_internal_only = true\n[ios]\ntestflight_internal_only = false\n",
    )
    .expect_err("contradictory testflight_internal_only must fail");
    assert!(matches!(
        conflict_ios,
        ManifestError::InvalidField { field: "ios.testflight_internal_only", .. }
    ));

    // Contradictions involving `[package.ios].testflight_internal_only` must also be rejected.
    for toml in [
        "[apple]\ntestflight_internal_only = true\n[package.ios]\ntestflight_internal_only = false\n",
        "[apple]\ntestflight_internal_only = false\n[package.ios]\ntestflight_internal_only = true\n",
        "[ios]\ntestflight_internal_only = true\n[package.ios]\ntestflight_internal_only = false\n",
        "[ios]\ntestflight_internal_only = false\n[package.ios]\ntestflight_internal_only = true\n",
    ] {
        let err = NvManifest::parse_toml(toml)
            .expect_err("contradictory [package.ios].testflight_internal_only must fail");
        assert!(
            matches!(err, ManifestError::InvalidField { field: "package.ios.testflight_internal_only", .. }),
            "unexpected error for {toml}: {err:?}"
        );
    }

    for method in ["ad-hoc", "development", "enterprise"] {
        let err_pkg = NvManifest::parse_toml(&format!(
            "[package.ios]\nexport_method = \"{method}\"\ntestflight_internal_only = true\n"
        ))
        .expect_err("non-AppStore export_method with package.ios.testflight_internal_only must fail");
        assert!(matches!(
            err_pkg,
            ManifestError::InvalidField { field: "package.ios.testflight_internal_only", .. }
        ));

        let err_apple = NvManifest::parse_toml(&format!(
            "[apple]\ntestflight_internal_only = true\n[package.ios]\nexport_method = \"{method}\"\n"
        ))
        .expect_err("non-AppStore export_method with apple.testflight_internal_only must fail");
        assert!(matches!(
            err_apple,
            ManifestError::InvalidField { field: "apple.testflight_internal_only", .. }
        ));
    }
}
