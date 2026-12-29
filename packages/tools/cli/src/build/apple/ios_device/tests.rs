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
        false,
    );
    assert!(asc_upload.contains("<key>destination</key>\n  <string>upload</string>"));
    assert!(asc_upload.contains("<key>method</key>\n  <string>app-store-connect</string>"));
    assert!(asc_upload.contains("<key>signingStyle</key>\n  <string>automatic</string>"));
    assert!(asc_upload.contains("<key>teamID</key>\n  <string>A1B2C3D4E5</string>"));
    assert!(asc_upload.contains("<key>manageAppVersionAndBuildNumber</key>\n  <false/>"));
    assert!(asc_upload.contains("<key>uploadSymbols</key>\n  <true/>"));
    assert!(!asc_upload.contains("testFlightInternalTestingOnly"));

    let asc_internal = render_ios_export_options_plist(
        IosExportMethod::AppStoreConnect,
        true,
        Some("A1B2C3D4E5"),
        None,
        None,
        true,
    );
    assert!(asc_internal.contains("<key>testFlightInternalTestingOnly</key>\n  <true/>"));

    let asc_export = render_ios_export_options_plist(
        IosExportMethod::AppStoreConnect,
        false,
        Some("A1B2C3D4E5"),
        None,
        None,
        false,
    );
    assert!(asc_export.contains("<key>destination</key>\n  <string>export</string>"));
    assert!(asc_export.contains("<key>method</key>\n  <string>app-store-connect</string>"));
    assert!(asc_export.contains("<key>uploadSymbols</key>\n  <true/>"));
    assert!(!asc_export.contains("testFlightInternalTestingOnly"));

    let ad_hoc = render_ios_export_options_plist(
        IosExportMethod::AdHoc,
        false,
        Some("A1B2C3D4E5"),
        None,
        None,
        true,
    );
    assert!(ad_hoc.contains("<key>destination</key>\n  <string>export</string>"));
    assert!(ad_hoc.contains("<key>method</key>\n  <string>ad-hoc</string>"));
    assert!(!ad_hoc.contains("uploadSymbols"));
    assert!(!ad_hoc.contains("testFlightInternalTestingOnly"));

    let dev = render_ios_export_options_plist(IosExportMethod::Development, false, None, None, None, false);
    assert!(dev.contains("<key>destination</key>\n  <string>export</string>"));
    assert!(dev.contains("<key>method</key>\n  <string>development</string>"));
    assert!(!dev.contains("teamID"));

    let ent = render_ios_export_options_plist(
        IosExportMethod::Enterprise,
        false,
        Some("TEAM999999"),
        None,
        None,
        false,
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
            ("asc-internal.plist", &asc_internal),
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
fn ios_internal_only_flag_validates_target_and_export_method() {
    use clap::Parser;
    use crate::build::options::BuildProfileCliArgs;
    use crate::build::target::{validate_run_target_flags, AppRunOptions};
    use crate::{Cli, Commands};

    // CLI clap parser wires `--internal-only` on `nv build --target ios`.
    let parsed = Cli::try_parse_from(["nv", "build", "--target", "ios", "--upload", "--internal-only"])
        .expect("parse --internal-only");
    match parsed.command {
        Commands::Build(args) => assert!(args.profile_args.internal_only),
        _ => panic!("expected Commands::Build"),
    }

    let env = MapEnv::default();
    let ok = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions {
            profile_args: BuildProfileCliArgs { internal_only: true, ..Default::default() },
            ..Default::default()
        },
        &env,
    )
    .expect("--internal-only on ios implies archive + app-store-connect");
    assert!(ok.internal_only);
    assert!(ok.archive);
    assert_eq!(ok.export_method, Some(IosExportMethod::AppStoreConnect));

    // Rejects non-AppStore export methods cleanly.
    for bad_method in ["ad-hoc", "development", "enterprise"] {
        let err = validate_build_target_flags_with_env(
            BuildTarget::Ios,
            &AppBuildOptions {
                export: Some(bad_method.to_owned()),
                profile_args: BuildProfileCliArgs { internal_only: true, ..Default::default() },
                ..Default::default()
            },
            &env,
        )
        .expect_err("non-AppStore export with --internal-only must fail");
        assert!(err.contains("--internal-only") && err.contains("app-store-connect"), "{err}");
    }

    // Rejects non-iOS targets, --xcode-only, and `nv run`.
    let err_android = validate_build_target_flags_with_env(
        BuildTarget::Android,
        &AppBuildOptions {
            profile_args: BuildProfileCliArgs { internal_only: true, ..Default::default() },
            ..Default::default()
        },
        &env,
    )
    .expect_err("--internal-only on android must fail");
    assert!(err_android.contains("--internal-only"), "{err_android}");

    let err_xcode = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions {
            xcode_only: true,
            profile_args: BuildProfileCliArgs { internal_only: true, ..Default::default() },
            ..Default::default()
        },
        &env,
    )
    .expect_err("--xcode-only + --internal-only must fail");
    assert!(err_xcode.contains("--xcode-only"), "{err_xcode}");

    let err_run = validate_run_target_flags(
        BuildTarget::Ios,
        &AppRunOptions {
            profile_args: BuildProfileCliArgs { internal_only: true, ..Default::default() },
            ..Default::default()
        },
    )
    .expect_err("nv run --internal-only must fail");
    assert!(err_run.contains("--internal-only"), "{err_run}");

    // `--submit` cannot be combined with `--internal-only`.
    let err_submit = validate_build_target_flags_with_env(
        BuildTarget::Ios,
        &AppBuildOptions {
            submit: true,
            profile_args: BuildProfileCliArgs { internal_only: true, ..Default::default() },
            ..Default::default()
        },
        &env,
    )
    .expect_err("--submit + --internal-only must fail");
    assert!(err_submit.contains("--submit") && err_submit.contains("--internal-only"), "{err_submit}");

    // `--companion` validates `--internal-only` (rejects non-iOS, --xcode-only, --submit; allows ios).
    use crate::build::companion::validate_companion_flags;
    use crate::build::host_cache::HostShell;
    validate_companion_flags(
        BuildTarget::Ios,
        None,
        &AppBuildOptions {
            companion: true,
            profile_args: BuildProfileCliArgs { internal_only: true, ..Default::default() },
            ..Default::default()
        },
    )
    .expect("companion ios --internal-only is valid");
    let err_comp_android = validate_companion_flags(
        BuildTarget::Android,
        Some(HostShell::Compose),
        &AppBuildOptions {
            companion: true,
            profile_args: BuildProfileCliArgs { internal_only: true, ..Default::default() },
            ..Default::default()
        },
    )
    .expect_err("companion android --internal-only must fail");
    assert!(err_comp_android.contains("--internal-only"), "{err_comp_android}");
    let err_comp_xcode = validate_companion_flags(
        BuildTarget::Ios,
        None,
        &AppBuildOptions {
            companion: true,
            xcode_only: true,
            profile_args: BuildProfileCliArgs { internal_only: true, ..Default::default() },
            ..Default::default()
        },
    )
    .expect_err("companion --xcode-only + --internal-only must fail");
    assert!(err_comp_xcode.contains("--xcode-only"), "{err_comp_xcode}");

    // `nv package --target macos --internal-only` rejects non-iOS cleanly, and `format_ios_package_plan`
    // surfaces `internal_only=true` when enabled.
    let pkg_parsed = Cli::try_parse_from(["nv", "package", "--target", "macos", "--internal-only"])
        .expect("parse nv package --internal-only");
    match pkg_parsed.command {
        Commands::Package(pkg_args) => {
            let err_pkg = crate::cmd_package::run_package_command(pkg_args, Path::new("."))
                .expect_err("nv package --target macos --internal-only must fail");
            assert!(err_pkg.contains("--internal-only"), "{err_pkg}");
        }
        _ => panic!("expected Commands::Package"),
    }
    let m_internal = NvManifest::parse_toml("[apple]\ntestflight_internal_only = true\n").unwrap();
    let info = nativeview_cli::manifest::ManifestAppInfo::new("demo-app", "1.0.0", "demo_app");
    let sig = crate::build::package::ios::IosArchiveSigningOptions {
        team_id: "TEAM123456".to_owned(),
        export_method: IosExportMethod::AppStoreConnect,
        provisioning_profile_specifier: None,
        code_sign_identity: None,
        asc_auth_key: None,
    };
    let plan_txt = crate::build::package::ios::format_ios_package_plan(
        Path::new("/tmp/out"),
        &m_internal,
        &info,
        Some(Path::new("/tmp/out/DemoApp.xcodeproj")),
        Some(&sig),
        None,
    );
    assert!(plan_txt.contains("internal_only=true"), "{plan_txt}");

    // `--submit` combined with manifest `testflight_internal_only = true` is rejected by `run_build_command`,
    // and `nv package --target ios --internal-only --dry-run` wires `internal_only=true` (and rejects ad-hoc).
    let tmp = tempfile::tempdir().expect("tempdir");
    fs::write(
        tmp.path().join("Cargo.toml"),
        "[workspace]\n[package]\nname = \"submit-internal-demo\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[lib]\ncrate-type = [\"cdylib\"]\n",
    )
    .unwrap();
    fs::create_dir_all(tmp.path().join("src")).unwrap();
    fs::write(tmp.path().join("src/lib.rs"), "").unwrap();
    fs::write(
        tmp.path().join("nativeview.toml"),
        "[app]\nname = \"Demo\"\n[apple]\ntestflight_internal_only = true\n",
    )
    .unwrap();
    let fake_key = tmp.path().join("AuthKey.p8");
    fs::write(&fake_key, "fake-key").unwrap();
    let err_manifest_submit = crate::build::pipeline::run_build_command(
        AppBuildOptions {
            app_path: Some(tmp.path().to_path_buf()),
            target: Some("ios".to_owned()),
            submit: true,
            dry_run: true,
            asc_key_path: Some(fake_key),
            asc_key_id: Some("KEYID12345".to_owned()),
            asc_issuer_id: Some("00000000-0000-0000-0000-000000000000".to_owned()),
            ..Default::default()
        },
        tmp.path(),
    )
    .expect_err("--submit + manifest testflight_internal_only = true must fail");
    assert!(
        err_manifest_submit.contains("--submit") && err_manifest_submit.contains("testflight_internal_only"),
        "{err_manifest_submit}"
    );

    fs::write(tmp.path().join("nativeview.toml"), "[app]\nname = \"Demo\"\n").unwrap();
    let pkg_ios = Cli::try_parse_from([
        "nv", "package", &tmp.path().display().to_string(), "--target", "ios", "--internal-only", "--dry-run",
    ])
    .expect("parse nv package --target ios --internal-only --dry-run");
    match pkg_ios.command {
        Commands::Package(pkg_args) => {
            let out = crate::cmd_package::run_package_command(pkg_args, tmp.path())
                .expect("nv package --target ios --internal-only --dry-run");
            assert!(out.contains("internal_only=true"), "{out}");
        }
        _ => panic!("expected Commands::Package"),
    }

    fs::write(
        tmp.path().join("nativeview.toml"),
        "[app]\nname = \"Demo\"\n[package.ios]\nexport_method = \"ad-hoc\"\n",
    )
    .unwrap();
    let pkg_adhoc = Cli::try_parse_from([
        "nv", "package", &tmp.path().display().to_string(), "--target", "ios", "--internal-only", "--dry-run",
    ])
    .expect("parse nv package ad-hoc");
    match pkg_adhoc.command {
        Commands::Package(pkg_args) => {
            let err = crate::cmd_package::run_package_command(pkg_args, tmp.path())
                .expect_err("nv package --internal-only with ad-hoc export_method must fail");
            assert!(err.contains("app-store-connect"), "{err}");
        }
        _ => panic!("expected Commands::Package"),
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

fn synthetic_macho64(id_dylib: Option<&str>, load_dylibs: &[&str]) -> Vec<u8> {
    let mut cmds = Vec::new();
    let mut ncmds = 0u32;
    let push_dylib_cmd = |cmds: &mut Vec<u8>, ncmds: &mut u32, cmd: u32, path: &str| {
        let str_off = 24u32;
        let raw_len = 24 + path.len() + 1;
        let aligned = (raw_len + 7) & !7;
        cmds.extend_from_slice(&cmd.to_le_bytes());
        cmds.extend_from_slice(&(aligned as u32).to_le_bytes());
        cmds.extend_from_slice(&str_off.to_le_bytes());
        cmds.extend_from_slice(&0u32.to_le_bytes());
        cmds.extend_from_slice(&0u32.to_le_bytes());
        cmds.extend_from_slice(&0u32.to_le_bytes());
        cmds.extend_from_slice(path.as_bytes());
        cmds.resize(cmds.len() + (aligned - 24 - path.len()), 0);
        *ncmds += 1;
    };
    if let Some(id) = id_dylib {
        push_dylib_cmd(&mut cmds, &mut ncmds, 0x0D, id);
    }
    for &dep in load_dylibs {
        push_dylib_cmd(&mut cmds, &mut ncmds, 0x0C, dep);
    }
    let mut out = Vec::with_capacity(32 + cmds.len());
    out.extend_from_slice(&0xFEED_FACFu32.to_le_bytes()); // MH_MAGIC_64
    out.extend_from_slice(&0x0100_000Cu32.to_le_bytes()); // CPU_TYPE_ARM64
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&2u32.to_le_bytes()); // MH_EXECUTE
    out.extend_from_slice(&ncmds.to_le_bytes());
    out.extend_from_slice(&(cmds.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&cmds);
    out
}

#[test]
fn ios_device_distribution_validator_enforces_staticlib_linking_and_tn2435() {
    // 1. Link manifest with static updater + OTA guest archives and system frameworks PASSES.
    let static_manifest = parse_ios_link_manifest(
        "\
OBJECT:/tmp/build/main.mm.o
LIB:/tmp/build/libnv_runtime.a
LIB:/tmp/build/libnativeview_updater.a
LIB:/tmp/build/libnativeview_guest_wasm.a
FRAMEWORK:UIKit
FRAMEWORK:Foundation
FRAMEWORK:Security
",
    );
    assert!(validate_ios_device_link_manifest(&static_manifest).is_ok());
    assert!(static_manifest.runtime_libs.is_empty());
    assert_eq!(static_manifest.archive_inputs.len(), 4);

    // 2. Link manifest containing a bare `.dylib` FAILS CLOSED per Apple TN2435.
    let bad_manifest = parse_ios_link_manifest(
        "LIB:/tmp/build/libnv_runtime.a\nSHARED_LIB:/tmp/build/libnativeview_updater.dylib\n",
    );
    let err = validate_ios_device_link_manifest(&bad_manifest).unwrap_err();
    assert!(err.contains("TN2435") && err.contains("libnativeview_updater.dylib"), "{err}");

    // 3. Exported iOS `.app` bundle with statically linked updater+OTA guest and valid NvApp.framework PASSES.
    let tmp = tempfile::tempdir().unwrap();
    let app_bundle = tmp.path().join("Demo.app");
    fs::create_dir_all(app_bundle.join("Frameworks/NvApp.framework")).unwrap();
    fs::write(
        app_bundle.join("Info.plist"),
        "<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>",
    )
    .unwrap();
    fs::write(
        app_bundle.join("Demo"),
        synthetic_macho64(
            None,
            &[
                "/System/Library/Frameworks/UIKit.framework/UIKit",
                "/System/Library/Frameworks/Security.framework/Security",
                "@rpath/NvApp.framework/NvApp",
            ],
        ),
    )
    .unwrap();
    fs::write(
        app_bundle.join("Frameworks/NvApp.framework/Info.plist"),
        "<plist><dict><key>CFBundleExecutable</key><string>NvApp</string></dict></plist>",
    )
    .unwrap();
    fs::write(
        app_bundle.join("Frameworks/NvApp.framework/NvApp"),
        synthetic_macho64(
            Some("@rpath/NvApp.framework/NvApp"),
            &["/System/Library/Frameworks/Foundation.framework/Foundation"],
        ),
    )
    .unwrap();
    validate_ios_device_bundle_distribution_eligibility(&app_bundle)
        .expect("staticlib updater + OTA guest bundle should pass TN2435 validation");

    // 4. Standalone `.dylib` inside `Frameworks/` FAILS CLOSED!
    let stray_dylib = app_bundle.join("Frameworks/libnativeview_updater.dylib");
    fs::write(&stray_dylib, b"stub").unwrap();
    let dylib_err = validate_ios_device_bundle_distribution_eligibility(&app_bundle).unwrap_err();
    assert!(dylib_err.contains("TN2435") && dylib_err.contains("libnativeview_updater.dylib"), "{dylib_err}");
    fs::remove_file(&stray_dylib).unwrap();

    // 5. Main binary with `LC_LOAD_DYLIB @rpath/libnativeview_guest_wasm.dylib` FAILS CLOSED!
    fs::write(
        app_bundle.join("Demo"),
        synthetic_macho64(None, &["@rpath/libnativeview_guest_wasm.dylib"]),
    )
    .unwrap();
    let lc_err = validate_ios_device_bundle_distribution_eligibility(&app_bundle).unwrap_err();
    assert!(lc_err.contains("TN2435") && lc_err.contains("libnativeview_guest_wasm.dylib"), "{lc_err}");

    // 6. Framework bundle with bad `LC_ID_DYLIB` FAILS CLOSED!
    fs::write(
        app_bundle.join("Demo"),
        synthetic_macho64(None, &["@rpath/NvApp.framework/NvApp"]),
    )
    .unwrap();
    fs::write(
        app_bundle.join("Frameworks/NvApp.framework/NvApp"),
        synthetic_macho64(Some("@rpath/NvApp.dylib"), &[]),
    )
    .unwrap();
    let fw_err = validate_ios_device_bundle_distribution_eligibility(&app_bundle).unwrap_err();
    assert!(fw_err.contains("TN2435") && fw_err.contains("LC_ID_DYLIB"), "{fw_err}");

    // 7. Framework missing `LC_ID_DYLIB` FAILS CLOSED!
    fs::write(
        app_bundle.join("Frameworks/NvApp.framework/NvApp"),
        synthetic_macho64(None, &[]),
    )
    .unwrap();
    let missing_id_err = validate_ios_device_bundle_distribution_eligibility(&app_bundle).unwrap_err();
    assert!(missing_id_err.contains("missing required LC_ID_DYLIB"), "{missing_id_err}");

    // Restore valid framework and verify Apple Swift compatibility dylibs are allowed.
    fs::write(
        app_bundle.join("Frameworks/NvApp.framework/NvApp"),
        synthetic_macho64(
            Some("@rpath/NvApp.framework/NvApp"),
            &["@rpath/libswift_Concurrency.dylib"],
        ),
    )
    .unwrap();
    fs::write(app_bundle.join("Frameworks/libswift_Concurrency.dylib"), b"swift").unwrap();
    validate_ios_device_bundle_distribution_eligibility(&app_bundle)
        .expect("Apple libswift compatibility dylib must be permitted");

    // 8. Truncated/non-Mach-O main executable FAILS CLOSED!
    fs::write(app_bundle.join("Demo"), b"not-a-macho").unwrap();
    assert!(validate_ios_device_bundle_distribution_eligibility(&app_bundle).is_err());

    // 9. Missing main executable FAILS CLOSED!
    fs::remove_file(app_bundle.join("Demo")).unwrap();
    assert!(validate_ios_device_bundle_distribution_eligibility(&app_bundle).is_err());

    // 10. Development mode allows Xcode debug dylibs (`libMainThreadChecker.dylib`) while Distribution rejects them.
    fs::write(
        app_bundle.join("Demo"),
        synthetic_macho64(None, &["@rpath/libMainThreadChecker.dylib"]),
    )
    .unwrap();
    validate_ios_device_bundle(&app_bundle, IosBundleValidationMode::Development)
        .expect("Development mode must allow Xcode debug dylibs");
    assert!(validate_ios_device_bundle(&app_bundle, IosBundleValidationMode::Distribution).is_err());

    // 11. `reconcile_ios_framework_dir` removes stale frameworks while keeping expected ones.
    let stage = tmp.path().join("stage/Frameworks");
    fs::create_dir_all(stage.join("Stale.framework")).unwrap();
    fs::create_dir_all(stage.join("NvApp.framework")).unwrap();
    let extra = reconcile_ios_framework_dir(&stage, &[], true).unwrap();
    assert!(extra.is_empty());
    assert!(!stage.join("Stale.framework").exists());
    assert!(stage.join("NvApp.framework").is_dir());

    // 12. Fat universal Mach-O (both FAT_MAGIC BE and FAT_CIGAM LE) validates EVERY slice independently.
    let slice_ok = synthetic_macho64(Some("@rpath/NvApp.framework/NvApp"), &[]);
    let slice_bad = synthetic_macho64(Some("@rpath/Wrong.dylib"), &[]);
    let build_fat = |little_endian: bool, s1: &[u8], s2: &[u8]| -> Vec<u8> {
        let mut out = Vec::new();
        let off1 = 8 + 40u32;
        let off2 = off1 + s1.len() as u32;
        let push_u32 = |buf: &mut Vec<u8>, v: u32| {
            buf.extend_from_slice(&if little_endian { v.to_le_bytes() } else { v.to_be_bytes() });
        };
        out.extend_from_slice(&if little_endian { 0xBEBA_FECAu32 } else { 0xCAFE_BABEu32 }.to_be_bytes());
        push_u32(&mut out, 2);
        for (off, sz) in [(off1, s1.len() as u32), (off2, s2.len() as u32)] {
            push_u32(&mut out, 0x0100_000C);
            push_u32(&mut out, 0);
            push_u32(&mut out, off);
            push_u32(&mut out, sz);
            push_u32(&mut out, 0);
        }
        out.extend_from_slice(s1);
        out.extend_from_slice(s2);
        out
    };
    for le in [false, true] {
        let bad_fat = build_fat(le, &slice_ok, &slice_bad);
        fs::write(app_bundle.join("Frameworks/NvApp.framework/NvApp"), &bad_fat).unwrap();
        let err = validate_ios_device_bundle(&app_bundle, IosBundleValidationMode::Distribution)
            .expect_err("second slice with bad LC_ID_DYLIB must fail");
        assert!(err.contains("slice #1") && err.contains("LC_ID_DYLIB"), "le={le}: {err}");
    }
}
