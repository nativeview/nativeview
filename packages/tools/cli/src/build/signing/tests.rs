//! Comprehensive unit and live macOS integration tests for cross-platform application code signing
//! across Apple (macOS/iOS/XCFramework), Android (APK/AAB), Windows (Authenticode), and Linux (GPG/hook).

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{
    AndroidArtifactFormat, LinuxSignTool, ManifestAppInfo, NvManifest, SigningModeConfig,
    WindowsSignTool,
};

use super::android::{
    build_android_aab_sign_commands, build_android_apk_sign_commands, gradle_release_signing_env,
    resolve_android_signing, ResolvedAndroidSigning,
};
use super::apple::{
    apple_signing_stamp_bytes, build_apple_codesign_commands, build_apple_notarize_commands,
    collect_nested_apple_signables, embedded_provisioning_profile_dest, resolve_apple_signing,
    AppleNotarizeAuth, ApplePlatform, ResolvedAppleMode, ResolvedAppleSigning,
};

use super::linux::{
    build_linux_sign_commands, detached_signature_path, resolve_linux_signing, ResolvedLinuxSigning,
};
use super::plan::{
    append_android_signing_plan, append_apple_signing_plan, append_linux_signing_plan,
    append_windows_signing_plan, append_xcframework_signing_plan,
};
use super::windows::{
    build_windows_sign_commands, resolve_windows_signing, select_windows_tool,
    ResolvedWindowsSigning, ResolvedWindowsTool, WindowsCertSource,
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
    assert_eq!(apk_cmds[0].format_redacted(), "zipalign -p -f 4 /tmp/unsigned.apk /tmp/aligned.apk");
    let sign_line = apk_cmds[1].format_redacted();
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
}

#[test]
fn windows_authenticode_resolution_tools_commands_and_redaction() {
    let manifest = NvManifest::parse_toml(
        r#"
[signing]
mode = "release"
[signing.windows]
tool = "auto"
timestamp = true
digest_algorithm = "sha256"
description = "My App"
description_url = "https://example.com"
"#,
    )
    .unwrap();

    // Missing cert fails closed.
    let err_cert = resolve_windows_signing(
        &manifest,
        &SigningCliArgs::default(),
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(err_cert.contains("NV_SIGN_WINDOWS_PFX"), "got: {err_cert}");

    // Timestamp required without URL fails closed.
    let err_tsa = resolve_windows_signing(
        &manifest,
        &SigningCliArgs { pfx: Some(PathBuf::from("cert.pfx")), ..Default::default() },
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(err_tsa.contains("NV_SIGN_WINDOWS_TIMESTAMP_URL"), "got: {err_tsa}");

    // Both PFX and thumbprint is rejected as ambiguous.
    let err_both = resolve_windows_signing(
        &manifest,
        &SigningCliArgs {
            pfx: Some(PathBuf::from("cert.pfx")),
            cert_thumbprint: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
            timestamp_url: Some("https://tsa.example.invalid/rfc3161".to_owned()),
            ..Default::default()
        },
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(err_both.contains("ambiguous"), "got: {err_both}");

    // Full PFX + password + timestamp URL resolves cleanly and redacts password across all 3 tools.
    let pfx_secret = "win-pfx-secret-5555";
    let env = MapEnv::from_pairs(&[
        ("NV_SIGN_WINDOWS_PFX", "certs/code.pfx"),
        ("NV_SIGN_WINDOWS_PFX_PASS", pfx_secret),
        ("NV_SIGN_WINDOWS_TIMESTAMP_URL", "https://tsa.example.invalid/rfc3161"),
    ]);
    let resolved = resolve_windows_signing(
        &manifest,
        &SigningCliArgs::default(),
        Path::new(BASE_DIR),
        &env,
    )
    .unwrap();
    let ResolvedWindowsSigning::Authenticode(ref cfg) = resolved else {
        panic!("expected Authenticode");
    };
    assert!(matches!(cfg.cert, WindowsCertSource::Pfx { .. }));

    // Tool auto-selection & fail-closed missing tool check.
    assert_eq!(
        select_windows_tool(cfg, true, |b| b == "signtool").unwrap(),
        ResolvedWindowsTool::Signtool
    );
    assert_eq!(
        select_windows_tool(cfg, false, |b| b == "osslsigncode").unwrap(),
        ResolvedWindowsTool::Osslsigncode
    );
    assert_eq!(
        select_windows_tool(cfg, false, |b| b == "rcodesign").unwrap(),
        ResolvedWindowsTool::Rcodesign
    );
    assert!(select_windows_tool(cfg, false, |_| false).is_err());

    let exe = Path::new("/out/app.exe");
    let staged = Path::new("/out/app.exe.signed-tmp");
    for tool in [
        ResolvedWindowsTool::Signtool,
        ResolvedWindowsTool::Osslsigncode,
        ResolvedWindowsTool::Rcodesign,
    ] {
        let cmds = build_windows_sign_commands(cfg, tool, exe, staged, None).unwrap();
        let joined: String = cmds.iter().map(|c| c.format_redacted()).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("<redacted:NV_SIGN_WINDOWS_PFX_PASS>"), "tool={tool:?}\n{joined}");
        assert!(joined.contains("https://tsa.example.invalid/rfc3161"), "tool={tool:?}\n{joined}");
        assert!(!joined.contains(pfx_secret), "secret leaked for {tool:?}:\n{joined}");
    }

    // Thumbprint mode builds `signtool sign /fd sha256 /sha1 <HEX>`.
    let thumb_manifest = NvManifest::parse_toml(
        "[signing.windows]\ntool = \"signtool\"\nthumbprint = \"0123456789abcdef0123456789abcdef01234567\"\n",
    )
    .unwrap();
    let thumb_res = resolve_windows_signing(
        &thumb_manifest,
        &SigningCliArgs::default(),
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap();
    let ResolvedWindowsSigning::Authenticode(ref tcfg) = thumb_res else {
        panic!("expected thumbprint Authenticode");
    };
    let tcmds = build_windows_sign_commands(tcfg, ResolvedWindowsTool::Signtool, exe, staged, None)
        .unwrap();
    assert_eq!(
        tcmds[0].format_redacted(),
        "signtool sign /fd sha256 /sha1 0123456789ABCDEF0123456789ABCDEF01234567 /out/app.exe"
    );

    // Dry-run plan redacts PFX password.
    let mut plan_out = String::new();
    append_windows_signing_plan(&mut plan_out, &manifest, &SigningCliArgs::default(), &[exe], Path::new(BASE_DIR), &env).unwrap();
    assert!(!plan_out.contains(pfx_secret));
    assert!(plan_out.contains("<redacted:NV_SIGN_WINDOWS_PFX_PASS>"));
}

#[test]
fn linux_gpg_and_hook_signing_resolution_commands_and_redaction() {
    let manifest = NvManifest::parse_toml(
        r#"
[signing]
mode = "release"
[signing.linux]
tool = "gpg"
armor = true
digest_algorithm = "SHA512"
"#,
    )
    .unwrap();

    // Missing GPG key in release mode fails closed.
    let err = resolve_linux_signing(
        &manifest,
        &SigningCliArgs::default(),
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(err.contains("NV_SIGN_LINUX_GPG_KEY"), "got: {err}");

    let passphrase_secret = "gpg-passphrase-secret-1234";
    let env = MapEnv::from_pairs(&[
        ("NV_SIGN_LINUX_GPG_KEY", "ABCDEF0123456789"),
        ("NV_SIGN_LINUX_GPG_PASSPHRASE", passphrase_secret),
        ("NV_SIGN_LINUX_GPG_HOMEDIR", "/tmp/ci-gnupg"),
    ]);
    let resolved = resolve_linux_signing(
        &manifest,
        &SigningCliArgs::default(),
        Path::new(BASE_DIR),
        &env,
    )
    .unwrap();
    let bin = Path::new("/out/nv_gtk_shell");
    let (cmds, sig_path) = build_linux_sign_commands(&resolved, bin);
    assert_eq!(sig_path, Some(detached_signature_path(bin, true)));
    assert_eq!(sig_path.unwrap(), PathBuf::from("/out/nv_gtk_shell.asc"));
    assert_eq!(cmds.len(), 2);
    let sign_line = cmds[0].format_redacted();
    assert_eq!(
        sign_line,
        "gpg --batch --yes --detach-sign --armor --digest-algo SHA512 --homedir /tmp/ci-gnupg --local-user ABCDEF0123456789 --pinentry-mode loopback --passphrase-fd 0 --output /out/nv_gtk_shell.asc /out/nv_gtk_shell"
    );
    assert!(!sign_line.contains(passphrase_secret));
    assert!(cmds[0].stdin_secret.is_some());
    assert_eq!(
        cmds[1].format_redacted(),
        "gpg --batch --homedir /tmp/ci-gnupg --verify /out/nv_gtk_shell.asc /out/nv_gtk_shell"
    );

    // Custom package hook mode.
    let hook_manifest = NvManifest::parse_toml(
        "[signing]\nmode = \"release\"\n[signing.linux]\ntool = \"hook\"\nhook_command = \"scripts/sign-pkg.sh\"\n",
    )
    .unwrap();
    let hook_res = resolve_linux_signing(
        &hook_manifest,
        &SigningCliArgs::default(),
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap();
    assert_eq!(hook_res, ResolvedLinuxSigning::Hook { command: "scripts/sign-pkg.sh".to_owned() });
    let (hcmds, hsig) = build_linux_sign_commands(&hook_res, bin);
    assert!(hsig.is_none());
    assert_eq!(hcmds[0].format_redacted(), "scripts/sign-pkg.sh /out/nv_gtk_shell");

    // Dry-run plan redacts GPG passphrase.
    let mut plan_out = String::new();
    append_linux_signing_plan(&mut plan_out, &manifest, &SigningCliArgs::default(), &[bin], Path::new(BASE_DIR), &env).unwrap();
    assert!(plan_out.contains("gpg detached"));
    assert!(!plan_out.contains(passphrase_secret));
}

#[test]
fn manifest_signing_enum_types_and_stamp_invalidation() {
    let parsed = NvManifest::parse_toml(
        r#"
[signing]
mode = "auto"
[signing.android]
format = "aab"
[signing.windows]
tool = "rcodesign"
[signing.linux]
tool = "hook"
"#,
    )
    .unwrap();
    assert_eq!(parsed.signing.mode, SigningModeConfig::Auto);
    assert_eq!(parsed.signing.android.format, AndroidArtifactFormat::Aab);
    assert_eq!(parsed.signing.windows.tool, WindowsSignTool::Rcodesign);
    assert_eq!(parsed.signing.linux.tool, LinuxSignTool::Hook);

    let cfg_a = ResolvedAppleSigning {
        platform: ApplePlatform::Macos,
        mode: ResolvedAppleMode::Adhoc,
        team_id: None,
        provisioning_profile: None,
        entitlements_file: None,
        notarize: None,
    };
    let cfg_b = ResolvedAppleSigning {
        platform: ApplePlatform::Macos,
        mode: ResolvedAppleMode::Certificate {
            identity: "Apple Development: Test".to_owned(),
            hardened_runtime: false,
            timestamp: true,
            keychain: None,
        },
        team_id: Some("A1B2C3D4E5".to_owned()),
        provisioning_profile: None,
        entitlements_file: None,
        notarize: None,
    };
    assert_ne!(
        apple_signing_stamp_bytes(&cfg_a).unwrap(),
        apple_signing_stamp_bytes(&cfg_b).unwrap()
    );
}

#[test]
fn nested_apple_signables_are_sorted_bottom_up() {
    let tmp = std::env::temp_dir().join(format!("nv-sign-nested-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let app = tmp.join("Demo.app");
    let inner_dylib = app.join("Contents/Frameworks/Inner.framework/Versions/A/libhelper.dylib");
    let inner_fw = app.join("Contents/Frameworks/Inner.framework");
    let app_dylib = app.join("Contents/Frameworks/libnv_app.dylib");
    fs::create_dir_all(inner_dylib.parent().unwrap()).unwrap();
    fs::write(&inner_dylib, b"stub").unwrap();
    fs::write(&app_dylib, b"stub").unwrap();

    let ordered = collect_nested_apple_signables(&app, Some(&app_dylib));
    let pos_helper = ordered.iter().position(|p| p == &inner_dylib).expect("inner dylib");
    let pos_fw = ordered.iter().position(|p| p == &inner_fw).expect("inner framework");
    assert!(pos_helper < pos_fw, "inner dylib must be signed before enclosing .framework: {ordered:?}");
    assert!(ordered.contains(&app_dylib));
    let _ = fs::remove_dir_all(&tmp);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_signing_rejects_associated_domains_without_a_profile() {
    let tmp = tempfile::tempdir().unwrap();
    let manifest = NvManifest::parse_toml(
        "[apple.entitlements]\n\"com.apple.developer.associated-domains\" = [\"applinks:example.com\"]\n",
    )
    .unwrap();
    let xml = manifest.emit_apple_entitlements_plist().unwrap();
    let entitlements_file = tmp.path().join("Entitlements.plist");
    fs::write(&entitlements_file, &xml).unwrap();
    for (entitlements_file, generated) in [
        (None, Some(xml.as_str())),
        (Some(entitlements_file), None),
    ] {
        let signing = ResolvedAppleSigning {
            platform: ApplePlatform::Macos,
            mode: ResolvedAppleMode::Adhoc,
            team_id: None,
            provisioning_profile: None,
            entitlements_file,
            notarize: None,
        };
        let error = super::apple::sign_apple_bundle_with_config(
            tmp.path(),
            &tmp.path().join("Example.app"),
            "Example",
            "org.example.app",
            None,
            generated,
            &signing,
        )
        .unwrap_err();
        assert!(error.contains("macOS Associated Domains requires a matching provisioning profile"));
    }
}
#[cfg(target_os = "macos")]
#[test]
fn live_macos_package_and_sign_bundle_with_keychain_entitlements_and_profile() {
    use crate::build::apple::macos_bundle::{package_macos_app_bundle, MacosBundleSpec};
    use crate::build::host_cache::HostShell;

    let tmp = std::env::temp_dir().join(format!("nv-live-macos-sign-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    // Compile a real tiny Mach-O executable and Mach-O dylib using system `clang` so
    // `install_name_tool`, `codesign`, and `codesign --verify --deep --strict` run end-to-end.
    let main_c = tmp.join("main.c");
    let lib_c = tmp.join("lib.c");
    let shell_bin = tmp.join("nv_test_shell");
    let app_dylib = tmp.join("libnv_test_app.dylib");
    fs::write(&main_c, "int main(void) { return 0; }\n").unwrap();
    fs::write(&lib_c, "int nv_stub(void) { return 42; }\n").unwrap();

    let cc_exe = std::process::Command::new("/usr/bin/clang")
        .args([main_c.to_str().unwrap(), "-o", shell_bin.to_str().unwrap()])
        .status()
        .expect("run clang for exe");
    assert!(cc_exe.success(), "clang exe compile failed");

    let cc_lib = std::process::Command::new("/usr/bin/clang")
        .args(["-dynamiclib", lib_c.to_str().unwrap(), "-o", app_dylib.to_str().unwrap()])
        .status()
        .expect("run clang for dylib");
    assert!(cc_lib.success(), "clang dylib compile failed");

    let profile = tmp.join("dev.provisionprofile");
    fs::write(&profile, b"dummy-provision-profile-payload").unwrap();

    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Signing Verify"
id = "io.github.nativeview.signing.verify"
executable = "SigningVerify"

[apple]
team_id = "A1B2C3D4E5"

[apple.entitlements]
"com.apple.security.app-sandbox" = false
"com.apple.application-identifier" = "$(AppIdentifierPrefix)io.github.nativeview.signing.verify"
"keychain-access-groups" = ["$(AppIdentifierPrefix)io.github.nativeview.signing.verify"]
"#,
    )
    .unwrap();
    let info = ManifestAppInfo::new("signing-verify", "0.1.0", "signing_verify");
    let signing = ResolvedAppleSigning {
        platform: ApplePlatform::Macos,
        mode: ResolvedAppleMode::Adhoc,
        team_id: Some("A1B2C3D4E5".to_owned()),
        provisioning_profile: Some(profile.clone()),
        entitlements_file: None,
        notarize: None,
    };

    let out_dir = tmp.join("out");
    let bundle = package_macos_app_bundle(&MacosBundleSpec {
        out_dir: &out_dir,
        manifest_dir: &out_dir,
        manifest: &manifest,
        info: &info,
        shell: HostShell::Macos,
        shell_binary: &shell_bin,
        app_dylib: Some(&app_dylib),
        runtime_libs: &[],
        host_modules: &[],
        build_number: None,
        strip_symbols: false,
        signing: &signing,
        auto_install_from_dmg: false,
        skip_notarize: false,
    })
    .expect("live macOS package + bottom-up ad-hoc sign + verify must succeed");

    assert!(bundle.app_bundle.is_dir());
    assert!(bundle.executable_path.is_file());
    assert!(bundle.dylib_path.as_ref().is_some_and(|p| p.is_file()));
    assert!(bundle.plist_path.is_file());
    let embedded_profile = bundle.app_bundle.join("Contents/embedded.provisionprofile");
    assert!(embedded_profile.is_file(), "provisioning profile must be copied into Contents/");
    assert_eq!(fs::read(&embedded_profile).unwrap(), b"dummy-provision-profile-payload");

    // Verify embedded entitlements via `codesign -d --entitlements :-` contain expanded team prefix.
    let dump = std::process::Command::new("codesign")
        .args(["-d", "--entitlements", ":-", bundle.app_bundle.to_str().unwrap()])
        .output()
        .expect("codesign dump entitlements");
    assert!(dump.status.success(), "codesign dump failed: {}", String::from_utf8_lossy(&dump.stderr));
    let ent_out = String::from_utf8_lossy(&dump.stdout);
    assert!(
        ent_out.contains("A1B2C3D4E5.io.github.nativeview.signing.verify"),
        "expected expanded team prefix in embedded entitlements, got:\n{ent_out}"
    );
    assert!(ent_out.contains("keychain-access-groups"), "got:\n{ent_out}");
    assert!(ent_out.contains("com.apple.application-identifier"), "got:\n{ent_out}");

    let _ = fs::remove_dir_all(&tmp);
}
