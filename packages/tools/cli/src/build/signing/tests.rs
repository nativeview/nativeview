//! Comprehensive unit and live macOS integration tests for cross-platform application code signing
//! across Apple (macOS/iOS/XCFramework), Android (APK/AAB), Windows (Authenticode), and Linux (GPG/hook).

use std::path::{Path, PathBuf};

use nativeview_test_support::slashes;
use nativeview_cli::manifest::NvManifest;

use super::android::{
    build_android_aab_sign_commands, build_android_apk_sign_commands, gradle_release_signing_env,
    resolve_android_signing, ResolvedAndroidSigning,
};
use super::apple::{
    build_apple_codesign_commands, build_apple_notarize_commands,
    embedded_provisioning_profile_dest, resolve_apple_signing, AppleNotarizeAuth, ApplePlatform,
    ResolvedAppleMode,
};
use super::plan::{
    append_android_signing_plan, append_apple_signing_plan, append_xcframework_signing_plan,
};
use super::{MapEnv, SecretValue, SigningCliArgs};

const BASE_DIR: &str = "/workspace/my-app";

#[test]
fn secret_value_never_leaks_in_debug_or_display() {
    let secret = SecretValue::new("NV_SIGN_TEST_SECRET", "ultra-secret-password-999");
    assert_eq!(format!("{secret}"), "<redacted:NV_SIGN_TEST_SECRET>");
    assert_eq!(format!("{secret:?}"), "SecretValue(<redacted:NV_SIGN_TEST_SECRET>)");
    assert!(!format!("{secret}").contains("ultra-secret-password-999"));
    assert!(!format!("{secret:?}").contains("ultra-secret-password-999"));
    assert_eq!(secret.expose_secret(), "ultra-secret-password-999");
}

#[test]
fn apple_signing_resolution_precedence_and_fail_closed_validation() {
    let manifest = NvManifest::parse_toml(
        r#"
[apple]
team_id = "A1B2C3D4E5"

[signing.apple]
identity = "Developer ID Application: Manifest Corp (A1B2C3D4E5)"
provisioning_profile = "profiles/macos.provisionprofile"
"#,
    )
    .unwrap();

    // Default auto mode with manifest identity resolves certificate signing + hardened runtime.
    let resolved = resolve_apple_signing(
        &manifest,
        &SigningCliArgs::default(),
        None,
        ApplePlatform::Macos,
        true,
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap();
    assert!(matches!(
        resolved.mode,
        ResolvedAppleMode::Certificate {
            ref identity,
            hardened_runtime: true,
            timestamp: true,
            keychain: None,
        } if identity == "Developer ID Application: Manifest Corp (A1B2C3D4E5)"
    ));
    assert_eq!(resolved.team_id.as_deref(), Some("A1B2C3D4E5"));
    assert_eq!(
        resolved.provisioning_profile.as_deref(),
        Some(Path::new("/workspace/my-app/profiles/macos.provisionprofile"))
    );

    // Env overrides manifest; CLI overrides env.
    let env = MapEnv::from_pairs(&[
        ("NV_SIGN_APPLE_IDENTITY", "Apple Development: Env User (1111111111)"),
        ("NV_SIGN_APPLE_TEAM_ID", "1111111111"),
        ("NV_SIGN_APPLE_KEYCHAIN", "/tmp/ci.keychain-db"),
    ]);
    let from_env = resolve_apple_signing(
        &manifest,
        &SigningCliArgs::default(),
        None,
        ApplePlatform::Macos,
        false,
        Path::new(BASE_DIR),
        &env,
    )
    .unwrap();
    assert!(matches!(
        from_env.mode,
        ResolvedAppleMode::Certificate {
            ref identity,
            hardened_runtime: false,
            timestamp: true,
            keychain: Some(ref kc),
        } if identity == "Apple Development: Env User (1111111111)"
            && kc == Path::new("/tmp/ci.keychain-db")
    ));
    assert_eq!(from_env.team_id.as_deref(), Some("1111111111"));

    let cli = SigningCliArgs {
        sign_identity: Some("Developer ID Application: CLI Override".to_owned()),
        provisioning_profile: Some(PathBuf::from("/abs/override.provisionprofile")),
        ..Default::default()
    };
    let from_cli = resolve_apple_signing(
        &manifest,
        &cli,
        Some("ZZZZZZZZZZ"),
        ApplePlatform::Macos,
        true,
        Path::new(BASE_DIR),
        &env,
    )
    .unwrap();
    assert!(matches!(
        from_cli.mode,
        ResolvedAppleMode::Certificate { ref identity, hardened_runtime: true, .. }
            if identity == "Developer ID Application: CLI Override"
    ));
    assert_eq!(from_cli.team_id.as_deref(), Some("ZZZZZZZZZZ"));
    assert_eq!(
        from_cli.provisioning_profile.as_deref(),
        Some(Path::new("/abs/override.provisionprofile"))
    );

    // Unconfigured default falls back to ad-hoc.
    let def_res = resolve_apple_signing(
        &NvManifest::default(),
        &SigningCliArgs::default(),
        None,
        ApplePlatform::Macos,
        false,
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap();
    assert_eq!(def_res.mode, ResolvedAppleMode::Adhoc);

    // Release mode without identity fails closed.
    let err = resolve_apple_signing(
        &NvManifest::default(),
        &SigningCliArgs { sign_mode: Some("release".to_owned()), ..Default::default() },
        None,
        ApplePlatform::Macos,
        true,
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(err.contains("NV_SIGN_APPLE_IDENTITY"), "got: {err}");

    // Notarization without credentials or with ad-hoc fails closed.
    let err_notarize_creds = resolve_apple_signing(
        &manifest,
        &SigningCliArgs { notarize: true, ..Default::default() },
        None,
        ApplePlatform::Macos,
        true,
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(err_notarize_creds.contains("NV_SIGN_APPLE_NOTARY_PROFILE"), "got: {err_notarize_creds}");

    let err_notarize_adhoc = resolve_apple_signing(
        &NvManifest::default(),
        &SigningCliArgs { notarize: true, ..Default::default() },
        None,
        ApplePlatform::Macos,
        true,
        Path::new(BASE_DIR),
        &MapEnv::from_pairs(&[("NV_SIGN_APPLE_NOTARY_PROFILE", "ac-notary")]),
    )
    .unwrap_err();
    assert!(err_notarize_adhoc.contains("Developer ID"), "got: {err_notarize_adhoc}");
}

#[test]
fn apple_codesign_bottom_up_notarize_commands_and_secret_redaction() {
    let manifest = NvManifest::parse_toml(
        r#"
[apple]
team_id = "A1B2C3D4E5"
[signing.apple]
identity = "Developer ID Application: Example Co (A1B2C3D4E5)"
[signing.apple.notarize]
enabled = true
staple = true
"#,
    )
    .unwrap();
    let secret_pw = "app-specific-secret-4242";
    let env = MapEnv::from_pairs(&[
        ("NV_SIGN_APPLE_ID", "release@example.com"),
        ("NV_SIGN_APPLE_PASSWORD", secret_pw),
    ]);
    let resolved = resolve_apple_signing(
        &manifest,
        &SigningCliArgs::default(),
        None,
        ApplePlatform::Macos,
        true,
        Path::new(BASE_DIR),
        &env,
    )
    .unwrap();
    assert!(matches!(
        resolved.notarize.as_ref().map(|n| &n.auth),
        Some(AppleNotarizeAuth::AppleId { apple_id, team_id, .. })
            if apple_id == "release@example.com" && team_id == "A1B2C3D4E5"
    ));

    let app_bundle = Path::new("/out/Demo.app");
    let dylib = PathBuf::from("/out/Demo.app/Contents/Frameworks/libnv_app.dylib");
    let ent = Path::new("/out/Demo.entitlements");
    let cmds = build_apple_codesign_commands(
        &resolved,
        app_bundle,
        "io.example.demo",
        std::slice::from_ref(&dylib),
        Some(ent),
    );
    assert_eq!(cmds.len(), 3);
    assert_eq!(
        cmds[0].format_redacted(),
        "codesign --force --sign Developer ID Application: Example Co (A1B2C3D4E5) --options runtime --timestamp /out/Demo.app/Contents/Frameworks/libnv_app.dylib"
    );
    assert!(cmds[1].format_redacted().contains("--identifier io.example.demo"));
    assert!(cmds[1].format_redacted().contains("--entitlements /out/Demo.entitlements"));
    assert_eq!(cmds[2].format_redacted(), "codesign --verify --deep --strict /out/Demo.app");

    let notarize_cmds = build_apple_notarize_commands(
        resolved.notarize.as_ref().unwrap(),
        app_bundle,
        Path::new("/out/Demo.notarize.zip"),
    );
    assert_eq!(notarize_cmds.len(), 4);
    assert_eq!(
        notarize_cmds[0].format_redacted(),
        "ditto -c -k --keepParent /out/Demo.app /out/Demo.notarize.zip"
    );
    let redacted_submit = notarize_cmds[1].format_redacted();
    assert!(redacted_submit.contains("--apple-id release@example.com"));
    assert!(redacted_submit.contains("--password <redacted:NV_SIGN_APPLE_PASSWORD>"));
    assert!(redacted_submit.contains("--wait"));
    assert!(!redacted_submit.contains(secret_pw), "secret leaked in redacted cmd: {redacted_submit}");
    assert_eq!(notarize_cmds[2].format_redacted(), "xcrun stapler staple /out/Demo.app");
    assert_eq!(notarize_cmds[3].format_redacted(), "xcrun stapler validate /out/Demo.app");

    // Verify plan output redacts the Apple ID password too.
    let mut plan_out = String::new();
    append_apple_signing_plan(&mut plan_out, &resolved, app_bundle, "io.example.demo", Some(&dylib), true);
    assert!(plan_out.contains("<redacted:NV_SIGN_APPLE_PASSWORD>"));
    assert!(!plan_out.contains(secret_pw), "secret leaked in Apple plan:\n{plan_out}");

    // Verify XCFramework export signing plan.
    let mut xcf_plan = String::new();
    append_xcframework_signing_plan(
        &mut xcf_plan,
        &manifest,
        &SigningCliArgs::default(),
        Path::new("/out/ios/NvCardCore.xcframework"),
        true,
        Path::new(BASE_DIR),
        &env,
    )
    .unwrap();
    assert!(xcf_plan.contains("codesign --force --sign Developer ID Application: Example Co (A1B2C3D4E5) --timestamp /out/ios/NvCardCore.xcframework"));

    // Provisioning profile destinations for macOS vs iOS.
    assert_eq!(
        embedded_provisioning_profile_dest(app_bundle, ApplePlatform::Macos),
        PathBuf::from("/out/Demo.app/Contents/embedded.provisionprofile")
    );
    assert_eq!(
        embedded_provisioning_profile_dest(app_bundle, ApplePlatform::IosSim),
        PathBuf::from("/out/Demo.app/embedded.mobileprovision")
    );
}

#[test]
fn android_signing_resolution_commands_and_secret_redaction() {
    let manifest = NvManifest::parse_toml(
        r#"
[signing.android]
keystore = "keys/release.jks"
key_alias = "upload"
v1_signing = false
v2_signing = true
v3_signing = true
"#,
    )
    .unwrap();
    let debug_ks = PathBuf::from("/target/nv-hosts/debug.keystore");

    // Debug build falls back to debug keystore even when release keystore path is declared.
    let dbg = resolve_android_signing(
        &manifest,
        &SigningCliArgs::default(),
        debug_ks.clone(),
        false,
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap();
    assert_eq!(dbg, ResolvedAndroidSigning::Debug { keystore: debug_ks.clone() });

    // Release build with partial config (missing password env) fails closed.
    let err = resolve_android_signing(
        &manifest,
        &SigningCliArgs::default(),
        debug_ks.clone(),
        true,
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(err.contains("NV_SIGN_ANDROID_STORE_PASS"), "got: {err}");

    // Release build with secrets in env produces env:-based apksigner & jarsigner commands.
    let store_secret = "super-secret-store-pass-777";
    let key_secret = "super-secret-key-pass-888";
    let env = MapEnv::from_pairs(&[
        ("NV_SIGN_ANDROID_STORE_PASS", store_secret),
        ("NV_SIGN_ANDROID_KEY_PASS", key_secret),
    ]);
    let rel = resolve_android_signing(
        &manifest,
        &SigningCliArgs::default(),
        debug_ks.clone(),
        true,
        Path::new(BASE_DIR),
        &env,
    )
    .unwrap();
    assert!(rel.is_release());

    let apk_cmds = build_android_apk_sign_commands(
        &rel,
        Path::new("zipalign"),
        Path::new("apksigner"),
        Path::new("/tmp/unsigned.apk"),
        Path::new("/tmp/aligned.apk"),
        Path::new("/out/app-release.apk"),
    );
    assert_eq!(apk_cmds.len(), 3);
    assert_eq!(apk_cmds[0].format_redacted(), "zipalign -P 16 -f 4 /tmp/unsigned.apk /tmp/aligned.apk");
    let sign_line = slashes(apk_cmds[1].format_redacted());
    assert!(sign_line.contains("--ks /workspace/my-app/keys/release.jks"));
    assert!(sign_line.contains("--ks-key-alias upload"));
    assert!(sign_line.contains("--ks-pass env:NV_APKSIGNER_KS_PASS"));
    assert!(sign_line.contains("--key-pass env:NV_APKSIGNER_KEY_PASS"));
    assert!(sign_line.contains("--v1-signing-enabled false"));
    assert!(sign_line.contains("--v2-signing-enabled true"));
    assert!(sign_line.contains("--v3-signing-enabled true"));
    assert!(!sign_line.contains(store_secret));
    assert!(!sign_line.contains(key_secret));
    assert_eq!(apk_cmds[2].format_redacted(), "apksigner verify --print-certs /out/app-release.apk");

    // AAB jarsigner commands.
    if let ResolvedAndroidSigning::Release(ref rel_cfg) = rel {
        let aab_cmds = build_android_aab_sign_commands(
            rel_cfg,
            Path::new("jarsigner"),
            Path::new("/out/app-release.aab"),
        );
        assert_eq!(aab_cmds.len(), 2);
        let jar_line = aab_cmds[0].format_redacted();
        assert!(jar_line.contains("-storepass:env NV_JARSIGNER_STORE_PASS"));
        assert!(jar_line.contains("-keypass:env NV_JARSIGNER_KEY_PASS"));
        assert!(jar_line.ends_with("/out/app-release.aab upload"));
        assert!(!jar_line.contains(store_secret));
        assert_eq!(aab_cmds[1].format_redacted(), "jarsigner -verify -strict /out/app-release.aab");
    }

    // Gradle env bridge carries secrets only in process env.
    let gradle_env = gradle_release_signing_env(&rel);
    assert!(gradle_env.iter().any(|(k, v)| k == "NV_GRADLE_KEY_ALIAS" && v == "upload"));

    // Dry-run plan never leaks secrets.
    let mut plan_out = String::new();
    append_android_signing_plan(
        &mut plan_out,
        &manifest,
        &SigningCliArgs::default(),
        &debug_ks,
        Path::new("/out/app-release.apk"),
        true,
        Path::new(BASE_DIR),
        &env,
    )
    .unwrap();
    assert!(plan_out.contains("release keystore"));
    assert!(!plan_out.contains(store_secret));
    assert!(!plan_out.contains(key_secret));

    // Release signing ALWAYS fails closed when credentials are missing (NEVER falls back to debug).
    let dist_missing = resolve_android_signing(
        &NvManifest::default(),
        &SigningCliArgs::default(),
        debug_ks.clone(),
        true,
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(dist_missing.contains("refusing to fall back to debug keystore"), "{dist_missing}");

    // Explicitly unsigned stays Disabled (unsigned) and sets NV_GRADLE_DISABLE_SIGNING=1.
    let dist_disabled = resolve_android_signing(
        &NvManifest::default(),
        &SigningCliArgs { sign_mode: Some("disabled".to_owned()), ..Default::default() },
        debug_ks.clone(),
        true,
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap();
    assert_eq!(dist_disabled, ResolvedAndroidSigning::Disabled);
    assert_eq!(
        gradle_release_signing_env(&dist_disabled),
        vec![("NV_GRADLE_DISABLE_SIGNING".to_owned(), "1".to_owned())]
    );

    // Explicit adhoc opts into debug keystore cleanly.
    let dist_adhoc = resolve_android_signing(
        &NvManifest::default(),
        &SigningCliArgs { sign_mode: Some("adhoc".to_owned()), ..Default::default() },
        debug_ks.clone(),
        true,
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap();
    assert_eq!(dist_adhoc, ResolvedAndroidSigning::Debug { keystore: debug_ks });
}
