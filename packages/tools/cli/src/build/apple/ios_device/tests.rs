use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::macos_bundle::run_checked;
use super::*;
use crate::build::signing::EnvLookup;
use crate::build::target::{
    format_built_app_summary, validate_build_target_flags_with_env, AppBuildOptions, BuildTarget,
    BuiltAppArtifact,
};

#[derive(Default)]
struct MapEnv(BTreeMap<String, String>);

impl MapEnv {
    fn with(pairs: &[(&str, &str)]) -> Self {
        Self(pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect())
    }
}

impl EnvLookup for MapEnv {
    fn get_var(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
}

#[test]
fn parses_ios_link_manifest_deduplicating_libs_frameworks_and_flags() {
    let raw = "\
OBJECT:/tmp/a/main.mm.o
OBJECT:/tmp/a/OsModules.mm.o
OBJECT:/tmp/a/main.mm.o
LIB:/tmp/a/libnv_runtime.a
LIB:/tmp/a/libnv_runtime.a
LIB:/tmp/a/libnativeview_updater.dylib
SHARED_LIB:/tmp/a/libnativeview_updater.dylib
SHARED_LIBS:/tmp/a/libnv_audio.dylib;/tmp/a/libnv_camera.dylib
DYLIB:/tmp/a/libnv_camera.dylib
FRAMEWORK:UIKit
FRAMEWORK:Foundation
FRAMEWORK:UIKit
FRAMEWORK:Security
LINKFLAG:-liconv
LINKFLAG:-liconv
";
    let m = parse_ios_link_manifest(raw);
    assert_eq!(
        m.archive_inputs,
        vec![
            PathBuf::from("/tmp/a/main.mm.o"),
            PathBuf::from("/tmp/a/OsModules.mm.o"),
            PathBuf::from("/tmp/a/libnv_runtime.a"),
        ]
    );
    assert_eq!(
        m.runtime_libs,
        vec![
            PathBuf::from("/tmp/a/libnativeview_updater.dylib"),
            PathBuf::from("/tmp/a/libnv_audio.dylib"),
            PathBuf::from("/tmp/a/libnv_camera.dylib"),
        ]
    );
    assert_eq!(m.frameworks, vec!["UIKit", "Foundation", "Security"]);
    assert_eq!(m.link_flags, vec!["-liconv"]);
}

#[test]
fn export_options_plist_covers_all_methods_upload_export_and_plutil_lint() {
    use crate::build::package::ios::render_ios_export_options_plist;

    let asc_upload = render_ios_export_options_plist(
        IosExportMethod::AppStoreConnect,
        true,
        Some("A1B2C3D4E5"),
        None,
        None,
    );
    assert!(asc_upload.contains("<key>destination</key>\n  <string>upload</string>"));
    assert!(asc_upload.contains("<key>method</key>\n  <string>app-store-connect</string>"));
    assert!(asc_upload.contains("<key>signingStyle</key>\n  <string>automatic</string>"));
    assert!(asc_upload.contains("<key>teamID</key>\n  <string>A1B2C3D4E5</string>"));
    assert!(asc_upload.contains("<key>manageAppVersionAndBuildNumber</key>\n  <false/>"));
    assert!(asc_upload.contains("<key>uploadSymbols</key>\n  <true/>"));

    let asc_export = render_ios_export_options_plist(
        IosExportMethod::AppStoreConnect,
        false,
        Some("A1B2C3D4E5"),
        None,
        None,
    );
    assert!(asc_export.contains("<key>destination</key>\n  <string>export</string>"));
    assert!(asc_export.contains("<key>method</key>\n  <string>app-store-connect</string>"));
    assert!(asc_export.contains("<key>uploadSymbols</key>\n  <true/>"));

    let ad_hoc = render_ios_export_options_plist(
        IosExportMethod::AdHoc,
        false,
        Some("A1B2C3D4E5"),
        None,
        None,
    );
    assert!(ad_hoc.contains("<key>destination</key>\n  <string>export</string>"));
    assert!(ad_hoc.contains("<key>method</key>\n  <string>ad-hoc</string>"));
    assert!(!ad_hoc.contains("uploadSymbols"));

    let dev = render_ios_export_options_plist(IosExportMethod::Development, false, None, None, None);
    assert!(dev.contains("<key>destination</key>\n  <string>export</string>"));
    assert!(dev.contains("<key>method</key>\n  <string>development</string>"));
    assert!(!dev.contains("teamID"));

    let ent = render_ios_export_options_plist(
        IosExportMethod::Enterprise,
        false,
        Some("TEAM999999"),
        None,
        None,
    );
    assert!(ent.contains("<key>method</key>\n  <string>enterprise</string>"));
    assert!(ent.contains("<key>teamID</key>\n  <string>TEAM999999</string>"));

    #[cfg(target_os = "macos")]
    {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let tmp = env::temp_dir().join(format!("nv-export-options-lint-{nanos}"));
        fs::create_dir_all(&tmp).unwrap();
        for (name, xml) in [
            ("asc-upload.plist", &asc_upload),
            ("asc-export.plist", &asc_export),
            ("ad-hoc.plist", &ad_hoc),
            ("development.plist", &dev),
            ("enterprise.plist", &ent),
        ] {
            let p = tmp.join(name);
            fs::write(&p, xml).unwrap();
            run_checked("plutil", &["-lint".to_owned(), p.display().to_string()])
                .unwrap_or_else(|e| panic!("plutil -lint failed for {name}: {e}"));
        }
        let _ = fs::remove_dir_all(&tmp);
    }
}

#[test]
fn ios_build_number_validation_and_plist_override() {
    for ok in ["1", "42", "1.2.3", "20260416.1", " 7 "] {
        assert!(validate_build_number(ok).is_ok(), "expected valid build number: {ok:?}");
    }
    for bad in ["", "   ", "abc", "1.0-beta", ".1", "1.", "1..2", "1 2"] {
        assert!(validate_build_number(bad).is_err(), "expected invalid build number: {bad:?}");
    }

    let plist = "\
<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<plist version=\"1.0\">
<dict>
  <key>CFBundleShortVersionString</key>
  <string>1.2.3</string>
  <key>CFBundleVersion</key>
  <string>1.2.3</string>
</dict>
</plist>
";
    let updated = apply_plist_build_number(plist, Some("20260416.1"));
    assert!(updated.contains("<key>CFBundleShortVersionString</key>\n  <string>1.2.3</string>"));
    assert!(updated.contains("<key>CFBundleVersion</key>\n  <string>20260416.1</string>"));
    assert_eq!(apply_plist_build_number(plist, None), plist);
}

#[test]
fn ios_asc_auth_resolution_env_fallbacks_and_partial_errors() {
    let empty = MapEnv::default();
    assert_eq!(resolve_asc_auth_from(None, None, None, &empty).unwrap(), None);

    let full_cli = resolve_asc_auth_from(
        Some(Path::new("/keys/AuthKey.p8")),
        Some("KEY1234567"),
        Some("11111111-2222-3333-4444-555555555555"),
        &empty,
    )
    .unwrap()
    .unwrap();
    assert_eq!(full_cli.key_path, PathBuf::from("/keys/AuthKey.p8"));
    assert_eq!(full_cli.key_id, "KEY1234567");
    assert_eq!(full_cli.issuer_id, "11111111-2222-3333-4444-555555555555");

    let nv_env = MapEnv::with(&[
        ("NV_ASC_KEY_PATH", "/env/nv.p8"),
        ("NV_ASC_KEY_ID", "NVKEYID"),
        ("NV_ASC_ISSUER_ID", "nv-issuer-uuid"),
    ]);
    let from_nv = resolve_asc_auth_from(None, None, None, &nv_env).unwrap().unwrap();
    assert_eq!(from_nv.key_path, PathBuf::from("/env/nv.p8"));
    assert_eq!(from_nv.key_id, "NVKEYID");
    assert_eq!(from_nv.issuer_id, "nv-issuer-uuid");

    let asc_env = MapEnv::with(&[
        ("APP_STORE_CONNECT_KEY_PATH", "/env/asc.p8"),
        ("APP_STORE_CONNECT_KEY_ID", "ASCKEYID"),
        ("APP_STORE_CONNECT_ISSUER_ID", "asc-issuer-uuid"),
    ]);
    let from_asc = resolve_asc_auth_from(None, Some("CLIOVERRIDE"), None, &asc_env)
        .unwrap()
        .unwrap();
    assert_eq!(from_asc.key_path, PathBuf::from("/env/asc.p8"));
    assert_eq!(from_asc.key_id, "CLIOVERRIDE");
    assert_eq!(from_asc.issuer_id, "asc-issuer-uuid");

    // Partial credentials (1 of 3 or 2 of 3) must fail with a clear error.
    let err_one = resolve_asc_auth_from(Some(Path::new("/keys/AuthKey.p8")), None, None, &empty)
        .expect_err("1 of 3 ASC args must fail");
    assert!(err_one.contains("--asc-key-id") && err_one.contains("--asc-issuer-id"), "{err_one}");

    let err_two = resolve_asc_auth_from(
        Some(Path::new("/keys/AuthKey.p8")),
        Some("KEY1234567"),
        None,
        &empty,
    )
    .expect_err("2 of 3 ASC args must fail");
    assert!(err_two.contains("--asc-issuer-id") && !err_two.contains("--asc-key-id"), "{err_two}");
}

#[test]
fn ios_archive_export_upload_and_build_number_flag_validation() {
    let empty = MapEnv::default();

    // --archive / --export / --upload / --asc-* require --target ios.
    for bad_target in [BuildTarget::Macos, BuildTarget::IosSim, BuildTarget::Android, BuildTarget::Web] {
        let err = validate_build_target_flags_with_env(
            bad_target,
            &AppBuildOptions { archive: true, ..Default::default() },
            &empty,
        )
        .expect_err("--archive must reject non-ios target");
        assert!(err.contains("--target ios"), "{err}");

        let err = validate_build_target_flags_with_env(
            bad_target,
            &AppBuildOptions { export: Some("ad-hoc".into()), ..Default::default() },
            &empty,
        )
        .expect_err("--export must reject non-ios target");
        assert!(err.contains("--target ios"), "{err}");

        let err = validate_build_target_flags_with_env(
            bad_target,
            &AppBuildOptions { upload: true, ..Default::default() },
            &empty,
        )
        .expect_err("--upload must reject non-ios target");
        assert!(err.contains("--target ios"), "{err}");

        let err = validate_build_target_flags_with_env(
            bad_target,
            &AppBuildOptions { asc_key_id: Some("ABC".into()), ..Default::default() },
            &empty,
        )
        .expect_err("--asc-* must reject non-ios target");
        assert!(err.contains("--target ios"), "{err}");
    }

    // --xcode-only conflicts with --archive, --export, --upload.
    for opts in [
        AppBuildOptions { xcode_only: true, archive: true, ..Default::default() },
        AppBuildOptions { xcode_only: true, export: Some("ad-hoc".into()), ..Default::default() },
        AppBuildOptions { xcode_only: true, upload: true, ..Default::default() },
    ] {
        let err = validate_build_target_flags_with_env(BuildTarget::Ios, &opts, &empty)
            .expect_err("--xcode-only must conflict with archive/export/upload");
        assert!(err.contains("--xcode-only"), "{err}");
    }

    // Invalid --export method rejected.
    let err = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions { export: Some("bogus".into()), ..Default::default() },
        &empty,
    )
    .expect_err("invalid --export method must fail");
    assert!(err.contains("app-store-connect"), "{err}");

    // --upload conflicts with non-app-store-connect --export.
    let err = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions { upload: true, export: Some("ad-hoc".into()), ..Default::default() },
        &empty,
    )
    .expect_err("--upload + --export ad-hoc must fail");
    assert!(err.contains("app-store-connect"), "{err}");

    // --upload implies archive + app-store-connect.
    let v_upload = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions { upload: true, ..Default::default() },
        &empty,
    )
    .unwrap();
    assert!(v_upload.archive);
    assert_eq!(v_upload.export_method, Some(IosExportMethod::AppStoreConnect));
    assert!(v_upload.upload);

    // --submit requires --target ios, conflicts with --xcode-only / non-ASC export, and requires ASC credentials.
    let err = validate_build_target_flags_with_env(
        BuildTarget::Macos,
        &AppBuildOptions { submit: true, ..Default::default() },
        &empty,
    )
    .expect_err("--submit must reject non-ios target");
    assert!(err.contains("--target ios"), "{err}");

    let err = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions { submit: true, ..Default::default() },
        &empty,
    )
    .expect_err("--submit without ASC credentials must fail");
    assert!(err.contains("App Store Connect API credentials"), "{err}");

    let asc_env = MapEnv::with(&[
        ("NV_ASC_KEY_PATH", "/keys/AuthKey.p8"),
        ("NV_ASC_KEY_ID", "KEY1234567"),
        ("NV_ASC_ISSUER_ID", "11111111-2222-3333-4444-555555555555"),
    ]);
    let v_submit = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions { submit: true, ..Default::default() },
        &asc_env,
    )
    .unwrap();
    assert!(v_submit.archive);
    assert_eq!(v_submit.export_method, Some(IosExportMethod::AppStoreConnect));
    assert!(v_submit.upload);
    assert!(v_submit.submit);
    assert!(v_submit.asc_auth.is_some());

    // --export ad-hoc implies archive.
    let v_export = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions { export: Some("ad-hoc".into()), ..Default::default() },
        &empty,
    )
    .unwrap();
    assert!(v_export.archive);
    assert_eq!(v_export.export_method, Some(IosExportMethod::AdHoc));
    assert!(!v_export.upload);

    // Partial ASC args rejected.
    let err = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions { asc_key_id: Some("K1".into()), ..Default::default() },
        &empty,
    )
    .expect_err("partial ASC credentials must fail");
    assert!(err.contains("incomplete App Store Connect API credentials"), "{err}");

    // --build-number allowed on Apple targets, rejected on non-Apple and invalid values.
    for apple in [BuildTarget::Ios, BuildTarget::IosSim, BuildTarget::Macos] {
        let v = validate_build_target_flags_with_env(
            apple,
            &AppBuildOptions { build_number: Some("100.2".into()), ..Default::default() },
            &empty,
        )
        .unwrap();
        assert_eq!(v.build_number.as_deref(), Some("100.2"));
    }
    let err = validate_build_target_flags_with_env(
        BuildTarget::Android,
        &AppBuildOptions { build_number: Some("100".into()), ..Default::default() },
        &empty,
    )
    .expect_err("--build-number on android must fail");
    assert!(err.contains("Apple targets"), "{err}");

    let err = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions { build_number: Some("1.0-rc1".into()), ..Default::default() },
        &empty,
    )
    .expect_err("invalid --build-number must fail");
    assert!(err.contains("invalid --build-number"), "{err}");
}

#[test]
fn ios_archive_summary_includes_archive_export_ipa_and_upload() {
    let summary = format_built_app_summary(&BuiltAppArtifact::IosDeviceApp {
        xcodeproj_dir: PathBuf::from("/out/Demo.xcodeproj"),
        app_bundle: Some(PathBuf::from("/out/Demo.xcarchive/Products/Applications/Demo.app")),
        archive_path: Some(PathBuf::from("/out/Demo.xcarchive")),
        export_dir: Some(PathBuf::from("/out/export")),
        ipa_path: Some(PathBuf::from("/out/export/Demo.ipa")),
        uploaded: true,
        submission_id: Some("sub-123".to_owned()),
        framework_dir: Some(PathBuf::from("/out/Frameworks/NvApp.framework")),
        bundle_id: "io.example.demo".to_owned(),
        team_id: Some("A1B2C3D4E5".to_owned()),
    });
    assert!(summary.contains("archive:   /out/Demo.xcarchive"), "{summary}");
    assert!(summary.contains("export:    /out/export"), "{summary}");
    assert!(summary.contains("ipa:       /out/export/Demo.ipa"), "{summary}");
    assert!(summary.contains("upload:    App Store Connect (uploaded)"), "{summary}");
    assert!(summary.contains("submit:    App Store Review (submission sub-123)"), "{summary}");
}
