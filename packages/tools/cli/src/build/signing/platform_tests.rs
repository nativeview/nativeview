//! Windows Authenticode, Linux GPG/hook, manifest signing enums, and live macOS signing tests
//! split out of `signing/tests.rs` to stay below the 650-line file invariant.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{
    AndroidArtifactFormat, LinuxSignTool, ManifestAppInfo, NvManifest, SigningModeConfig,
    WindowsSignTool,
};

use super::apple::{
    apple_signing_stamp_bytes, collect_nested_apple_signables, ApplePlatform, ResolvedAppleMode,
    ResolvedAppleSigning,
};
use super::linux::{
    build_linux_sign_commands, detached_signature_path, resolve_linux_signing, ResolvedLinuxSigning,
};
use super::plan::{append_linux_signing_plan, append_windows_signing_plan};
use super::windows::{
    build_windows_sign_commands, resolve_windows_signing, select_windows_tool,
    ResolvedWindowsSigning, ResolvedWindowsTool, WindowsCertSource,
};
use super::{MapEnv, SigningCliArgs};

const BASE_DIR: &str = "/workspace/my-app";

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

    let err_cert = resolve_windows_signing(
        &manifest,
        &SigningCliArgs::default(),
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(err_cert.contains("NV_SIGN_WINDOWS_PFX"), "got: {err_cert}");

    let err_tsa = resolve_windows_signing(
        &manifest,
        &SigningCliArgs { pfx: Some(PathBuf::from("cert.pfx")), ..Default::default() },
        Path::new(BASE_DIR),
        &MapEnv::default(),
    )
    .unwrap_err();
    assert!(err_tsa.contains("NV_SIGN_WINDOWS_TIMESTAMP_URL"), "got: {err_tsa}");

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

    let main_c = tmp.join("main.c");
    let lib_c = tmp.join("lib.c");
    let shell_bin = tmp.join("nv_test_shell");
    let app_dylib = tmp.join("libnv_test_app.dylib");
    fs::write(&main_c, "int main(void) { return 0; }\n").unwrap();
    fs::write(&lib_c, "int nv_stub(void) { return 42; }\n").unwrap();

    assert!(std::process::Command::new("/usr/bin/clang")
        .args([main_c.to_str().unwrap(), "-o", shell_bin.to_str().unwrap()])
        .status()
        .expect("run clang for exe")
        .success());
    assert!(std::process::Command::new("/usr/bin/clang")
        .args(["-dynamiclib", lib_c.to_str().unwrap(), "-o", app_dylib.to_str().unwrap()])
        .status()
        .expect("run clang for dylib")
        .success());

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
    let privacy_path = bundle.app_bundle.join("Contents/Resources/PrivacyInfo.xcprivacy");
    assert!(privacy_path.is_file(), "macOS bundle must stage PrivacyInfo.xcprivacy");
    assert!(fs::read_to_string(&privacy_path).unwrap().contains("NSPrivacyAccessedAPICategoryUserDefaults"));

    let embedded_profile = bundle.app_bundle.join("Contents/embedded.provisionprofile");
    assert!(embedded_profile.is_file(), "provisioning profile must be copied into Contents/");
    assert_eq!(fs::read(&embedded_profile).unwrap(), b"dummy-provision-profile-payload");

    let dump = std::process::Command::new("codesign")
        .args(["-d", "--entitlements", ":-", bundle.app_bundle.to_str().unwrap()])
        .output()
        .expect("codesign dump entitlements");
    assert!(dump.status.success(), "codesign dump failed: {}", String::from_utf8_lossy(&dump.stderr));
    let ent_out = String::from_utf8_lossy(&dump.stdout);
    assert!(ent_out.contains("A1B2C3D4E5.io.github.nativeview.signing.verify"), "got:\n{ent_out}");
    let _ = fs::remove_dir_all(&tmp);
}
