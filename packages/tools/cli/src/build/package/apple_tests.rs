//! Unit and live macOS integration tests for `build::package::{macos, ios}`.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};

use super::archive::read_tar_zst_entries;
use super::ios::{
    build_ios_archive_command, build_ios_archive_command_for, build_ios_export_archive_command,
    build_ios_sim_zip_command, find_exported_ipa, format_ios_package_plan, ios_sim_zip_path,
    package_ios_sim_zip_pure_rust, parse_mobileprovision_specifier, record_ios_package_manifest,
    render_ios_export_options_plist, resolve_ios_asc_auth_key,
    resolve_provisioning_profile_specifier, validate_archived_app_clip, xcodebuild_child_env,
    IosArchiveSigningOptions, IosManifestInputs,
};
use super::macos::{
    build_lipo_create_command, build_macos_productsign_commands, format_macos_package_plan,
    is_macho_universal_binary, macos_arch_label, package_macos_pkg, package_macos_tar_zst,
    render_macos_pkg_component_plist, render_macos_pkg_distribution_xml, resolve_macos_formats,
    resolve_macos_pkg_signing_identity, MacosPackageSpec, MacosPkgSpec,
    DEFAULT_MACOS_PKG_IDENTITY_ENV,
};
use super::zip::read_zip_entries;
use super::{PackageFormat, PackageManifest, PACKAGE_ARTIFACTS_FILENAME};
use crate::build::apple::ios_device::IosExportMethod;
use crate::build::apple::macos_bundle::set_mode;
use crate::build::host_cache::HostShell;
use crate::build::signing::apple::{
    AppleNotarizeAuth, ApplePlatform, ResolvedAppleMode, ResolvedAppleNotarize,
    ResolvedAppleSigning,
};
use crate::build::signing::MapEnv;

fn sample_macos_manifest() -> (NvManifest, ManifestAppInfo) {
    let toml = "\
[app]
name = \"Acme & Co\"
id = \"com.acme.demo\"
executable = \"AcmeDemo\"

[apple]
min_macos = \"14.2\"

[package.macos]
formats = [\"app\", \"dmg\", \"pkg\", \"tar.zst\"]
pkg_install_location = \"/Applications\"
pkg_identity_env = \"ACME_INSTALLER_ID\"
";
    let m = NvManifest::parse_toml(toml).expect("parse sample manifest");
    let info = ManifestAppInfo::new("acme-demo", "2.3.4", "acme_demo");
    (m, info)
}

#[test]
fn macos_pkg_component_plist_and_distribution_xml_enforce_invariants() {
    let plist = render_macos_pkg_component_plist("AcmeDemo.app");
    assert!(plist.contains("<key>BundleIsRelocatable</key>\n    <false/>"));
    assert!(plist.contains("<key>BundleHasStrictIdentifier</key>\n    <true/>"));
    assert!(plist.contains("<key>BundleIsVersionChecked</key>\n    <true/>"));
    assert!(plist.contains("<key>BundleOverwriteAction</key>\n    <string>upgrade</string>"));
    assert!(plist.contains("<string>AcmeDemo.app</string>"));

    let dist = render_macos_pkg_distribution_xml(
        "Acme & Co",
        "com.acme.demo",
        "2.3.4",
        "14.2",
        "universal",
        "AcmeDemo-component.pkg",
    );
    roxmltree::Document::parse(&dist).expect("valid Distribution.xml");
    assert!(dist.contains("<title>Acme &amp; Co</title>"));
    assert!(dist.contains("hostArchitectures=\"arm64,x86_64\""));
    assert!(dist.contains(
        "<domains enable_anywhere=\"false\" enable_currentUserHome=\"true\" enable_localSystem=\"true\"/>"
    ));
    assert!(dist.contains("<os-version min=\"14.2\"/>"));
    assert!(dist.contains("version=\"2.3.4\" onConclusion=\"none\">AcmeDemo-component.pkg"));

    // `<pkg-ref>` percent-encodes spaces, `#`, `%`, and `&` before XML escaping.
    let dist_encoded = render_macos_pkg_distribution_xml(
        "Acme & Co",
        "com.acme.demo",
        "2.3.4",
        "14.2",
        "universal",
        "Acme Studio #1 & 100%-component.pkg",
    );
    roxmltree::Document::parse(&dist_encoded).expect("percent-encoded Distribution.xml is valid XML");
    assert!(
        dist_encoded.contains(">Acme%20Studio%20%231%20%26%20100%25-component.pkg</pkg-ref>"),
        "{dist_encoded}"
    );
}

#[test]
fn macos_lipo_arch_detection_and_installer_identity_resolution() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let fat = tmp.path().join("fat");
    let thin = tmp.path().join("thin");
    fs::write(&fat, [0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 2]).unwrap();
    fs::write(&thin, [0xCF, 0xFA, 0xED, 0xFE, 0, 0, 0, 0]).unwrap();
    assert!(is_macho_universal_binary(&fat));
    assert!(!is_macho_universal_binary(&thin));
    assert_eq!(macos_arch_label(Some(&fat)), "universal");
    assert_eq!(macos_arch_label(Some(&thin)), std::env::consts::ARCH);
    assert_eq!(macos_arch_label(None), std::env::consts::ARCH);

    assert!(build_lipo_create_command(std::slice::from_ref(&thin), &fat).is_err());
    let lipo = build_lipo_create_command(&[thin.clone(), fat.clone()], Path::new("/out/app")).unwrap();
    assert!(lipo.format_redacted().starts_with("lipo -create "));

    let (manifest, _) = sample_macos_manifest();
    let env_default = MapEnv::from_pairs(&[(DEFAULT_MACOS_PKG_IDENTITY_ENV, "Developer ID Installer: Default")]);
    assert_eq!(
        resolve_macos_pkg_signing_identity(&manifest, &env_default).as_deref(),
        Some("Developer ID Installer: Default")
    );
    let env_custom = MapEnv::from_pairs(&[
        ("ACME_INSTALLER_ID", "Developer ID Installer: Custom"),
        (DEFAULT_MACOS_PKG_IDENTITY_ENV, "Developer ID Installer: Default"),
    ]);
    assert_eq!(
        resolve_macos_pkg_signing_identity(&manifest, &env_custom).as_deref(),
        Some("Developer ID Installer: Custom")
    );
    let sign_cmds = build_macos_productsign_commands(
        "Developer ID Installer: Custom",
        true,
        Some(Path::new("/tmp/build.keychain")),
        Path::new("/tmp/in.pkg"),
        Path::new("/tmp/out.pkg"),
    );
    assert!(sign_cmds[0].format_redacted().contains("productsign --sign Developer ID Installer: Custom --timestamp --keychain /tmp/build.keychain"));
    assert!(sign_cmds[1].format_redacted().contains("pkgutil --check-signature /tmp/out.pkg"));
}

#[test]
fn macos_dry_run_plan_error_guards_and_deterministic_tar_zst() {
    let (manifest, info) = sample_macos_manifest();
    let formats = resolve_macos_formats(&manifest, None).unwrap();
    assert_eq!(
        formats,
        vec![PackageFormat::App, PackageFormat::Dmg, PackageFormat::Pkg, PackageFormat::TarZst]
    );
    assert!(resolve_macos_formats(&manifest, Some(&[PackageFormat::Deb])).is_err());

    let signing = ResolvedAppleSigning {
        platform: ApplePlatform::Macos,
        mode: ResolvedAppleMode::Certificate {
            identity: "Developer ID Application: Acme".to_owned(),
            hardened_runtime: true,
            timestamp: true,
            keychain: None,
        },
        team_id: Some("A1B2C3D4E5".to_owned()),
        provisioning_profile: None,
        entitlements_file: None,
        notarize: Some(ResolvedAppleNotarize {
            auth: AppleNotarizeAuth::KeychainProfile("nv-notary".to_owned()),
            staple: true,
        }),
    };
    let slices = [PathBuf::from("/tmp/arm64"), PathBuf::from("/tmp/x86_64")];
    let plan = format_macos_package_plan(&MacosPackageSpec {
        out_dir: Path::new("/tmp/out"),
        manifest_dir: Path::new("/tmp/app"),
        manifest: &manifest,
        info: &info,
        shell: HostShell::Macos,
        shell_binary: Path::new("/tmp/bin"),
        universal_inputs: Some(&slices),
        app_dylib: None,
        universal_dylib_inputs: None,
        runtime_libs: &[],
        universal_runtime_libs: None,
        host_modules: &[],
        build_number: None,
        strip_symbols: true,
        formats: &formats,
        signing: &signing,
        pkg_installer_identity: Some("Developer ID Installer: Acme"),
        channel: "stable",
    });
    assert!(plan.contains("lipo -create /tmp/arm64 /tmp/x86_64"), "{plan}");
    assert!(plan.contains("hdiutil create") && plan.contains("hdiutil convert"), "{plan}");
    assert!(plan.contains("auto_install=true"), "{plan}");
    assert!(plan.contains("pkgbuild --root") && plan.contains("productbuild --distribution"), "{plan}");
    assert!(plan.contains("productsign --sign Developer ID Installer: Acme"), "{plan}");
    assert!(plan.contains("notarytool submit") && plan.contains("stapler staple"), "{plan}");
    assert!(plan.contains("AcmeDemo-v2.3.4-universal.tar.zst"), "{plan}");
    assert!(plan.contains(PACKAGE_ARTIFACTS_FILENAME), "{plan}");

    // Notarizing a .pkg without Developer ID Installer identity must fail fast.
    let err = package_macos_pkg(&MacosPkgSpec {
        out_dir: Path::new("/tmp/out"),
        manifest_dir: Path::new("/tmp/app"),
        manifest: &manifest,
        info: &info,
        app_bundle: Path::new("/tmp/AcmeDemo.app"),
        bundle_id: "com.acme.demo",
        arch_label: "aarch64",
        pkg_path: Path::new("/tmp/out/AcmeDemo.pkg"),
        signing: &signing,
        installer_identity: None,
    })
    .expect_err("notarizing unsigned pkg must fail");
    assert!(err.contains(DEFAULT_MACOS_PKG_IDENTITY_ENV), "{err}");

    // Deterministic .tar.zst updater archive preserves <App>.app/ root & bit-for-bit reproducibility.
    let tmp = tempfile::tempdir().expect("tempdir");
    let app = tmp.path().join("AcmeDemo.app");
    fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    fs::write(app.join("Contents/Info.plist"), b"<plist/>").unwrap();
    fs::write(app.join("Contents/MacOS/AcmeDemo"), b"\xCF\xFA\xED\xFEbinary").unwrap();
    set_mode(&app.join("Contents/MacOS/AcmeDemo"), 0o755).unwrap();
    let a1 = tmp.path().join("a1.tar.zst");
    let a2 = tmp.path().join("a2.tar.zst");
    package_macos_tar_zst(&app, &a1).unwrap();
    package_macos_tar_zst(&app, &a2).unwrap();
    assert_eq!(fs::read(&a1).unwrap(), fs::read(&a2).unwrap(), "macOS .tar.zst must be deterministic");
    let entries = read_tar_zst_entries(&a1).unwrap();
    let binary = entries.iter().find(|e| e.path == "AcmeDemo.app/Contents/MacOS/AcmeDemo").expect("the binary");
    // Only Unix knows which files can be run.
    assert!(!cfg!(unix) || binary.mode == 0o755, "{:o}", binary.mode);
}

#[test]
fn ios_mobileprovision_export_options_commands_and_manifest_recording() {
    let with_uuid = b"\x30\x82hdr<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>\
        <key>Name</key><string>App Store Dist</string>\
        <key>UUID</key><string>11112222-3333-4444-5555-666677778888</string>\
        </dict></plist>sig";
    assert_eq!(
        parse_mobileprovision_specifier(with_uuid).as_deref(),
        Some("11112222-3333-4444-5555-666677778888")
    );
    let name_only = b"cms<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>\
        <key>Name</key><string>Acme &amp; Dist</string></dict></plist>";
    assert_eq!(parse_mobileprovision_specifier(name_only).as_deref(), Some("Acme & Dist"));
    assert_eq!(parse_mobileprovision_specifier(b"not a plist"), None);
    assert_eq!(nativeview_cli::manifest::IosExportMethod::AdHoc, IosExportMethod::AdHoc);

    let tmp = tempfile::tempdir().expect("tempdir");
    let prof_path = tmp.path().join("dist.mobileprovision");
    fs::write(&prof_path, with_uuid).unwrap();
    assert_eq!(
        resolve_provisioning_profile_specifier(Some(&prof_path), &MapEnv::default()).as_deref(),
        Some("11112222-3333-4444-5555-666677778888")
    );

    let manual = render_ios_export_options_plist(
        IosExportMethod::AppStoreConnect,
        false,
        Some("A1B2C3D4E5"),
        Some("com.acme.app"),
        Some("UUID-9999"),
        false,
    );
    assert!(manual.contains("<key>signingStyle</key>\n  <string>manual</string>"));
    assert!(manual.contains("<key>com.acme.app</key>\n    <string>UUID-9999</string>"));
    assert!(manual.contains("<key>uploadSymbols</key>\n  <true/>"));
    assert!(!manual.contains("testFlightInternalTestingOnly"));

    let auto_upload = render_ios_export_options_plist(
        IosExportMethod::AppStoreConnect,
        true,
        Some("A1B2C3D4E5"),
        None,
        None,
        true,
    );
    assert!(auto_upload.contains("<key>destination</key>\n  <string>upload</string>"));
    assert!(auto_upload.contains("<key>signingStyle</key>\n  <string>automatic</string>"));
    assert!(auto_upload.contains("<key>testFlightInternalTestingOnly</key>\n  <true/>"));
    assert!(!auto_upload.contains("provisioningProfiles"));

    let env = MapEnv::from_pairs(&[
        ("NV_ASC_KEY_PATH", "/keys/AuthKey.p8"),
        ("NV_ASC_KEY_ID", "KEY999"),
        ("NV_ASC_ISSUER_ID", "ISSUER-UUID"),
    ]);
    let key = resolve_ios_asc_auth_key(&env).expect("resolve ASC key");
    let auto_opts = IosArchiveSigningOptions {
        team_id: "A1B2C3D4E5".to_owned(),
        export_method: IosExportMethod::AppStoreConnect,
        provisioning_profile_specifier: None,
        code_sign_identity: None,
        asc_auth_key: Some(key),
    };
    let arch_str = build_ios_archive_command(
        Path::new("/out/Demo.xcodeproj"),
        "Demo",
        "Release",
        Some(Path::new("/out/DerivedData")),
        Path::new("/out/Demo.xcarchive"),
        &auto_opts,
    )
    .format_redacted();
    assert!(arch_str.contains("CODE_SIGNING_ALLOWED=NO"));
    assert!(!arch_str.contains("-allowProvisioningUpdates"));
    assert!(!arch_str.contains("SKIP_INSTALL=NO"), "embedded/main archive must not override SKIP_INSTALL: {arch_str}");

    let local_auto_opts = IosArchiveSigningOptions { asc_auth_key: None, ..auto_opts.clone() };
    let local_arch_str = build_ios_archive_command(
        Path::new("/out/Demo.xcodeproj"),
        "Demo",
        "Release",
        Some(Path::new("/out/DerivedData")),
        Path::new("/out/Demo.xcarchive"),
        &local_auto_opts,
    )
    .format_redacted();
    assert!(local_arch_str.contains("-allowProvisioningUpdates"));
    assert!(!local_arch_str.contains("CODE_SIGNING_ALLOWED=NO"));

    let embedded_clip_str = build_ios_archive_command_for(
        Path::new("/out/Demo.xcodeproj"),
        "Demo",
        "Release",
        Some(Path::new("/out/DerivedData")),
        Path::new("/out/Demo.xcarchive"),
        &auto_opts,
        false,
    )
    .format_redacted();
    assert!(!embedded_clip_str.contains("SKIP_INSTALL=NO"), "embedded Clip must keep SKIP_INSTALL = YES: {embedded_clip_str}");

    let standalone_clip_str = build_ios_archive_command_for(
        Path::new("/out/Demo.xcodeproj"),
        "DemoClip",
        "Release",
        Some(Path::new("/out/DerivedData")),
        Path::new("/out/DemoClip.xcarchive"),
        &auto_opts,
        true,
    )
    .format_redacted();
    assert!(standalone_clip_str.contains("SKIP_INSTALL=NO"), "standalone Clip archive must pass SKIP_INSTALL=NO: {standalone_clip_str}");
    assert!(
        standalone_clip_str.find("SKIP_INSTALL=NO").unwrap()
            < standalone_clip_str.rfind("archive").unwrap(),
        "SKIP_INSTALL=NO must precede archive action: {standalone_clip_str}"
    );
    let exp_str = build_ios_export_archive_command(
        Path::new("/out/Demo.xcarchive"),
        Path::new("/out/ExportOptions.plist"),
        Some(Path::new("/out/export")),
        &auto_opts,
    )
    .format_redacted();
    assert!(
        exp_str.contains("-exportArchive")
            && exp_str.contains("-exportPath /out/export")
            && exp_str.contains("-allowProvisioningUpdates")
            && exp_str.contains("-authenticationKeyID KEY999")
    );

    let manual_opts = IosArchiveSigningOptions {
        provisioning_profile_specifier: Some("PROF-UUID".to_owned()),
        code_sign_identity: Some("Apple Distribution: Acme".to_owned()),
        asc_auth_key: None,
        ..auto_opts.clone()
    };
    let man_str = build_ios_archive_command(
        Path::new("/out/Demo.xcodeproj"),
        "Demo",
        "Release",
        None,
        Path::new("/out/Demo.xcarchive"),
        &manual_opts,
    )
    .format_redacted();
    assert!(man_str.contains("CODE_SIGN_STYLE=Manual") && man_str.contains("PROVISIONING_PROFILE_SPECIFIER=PROF-UUID"));
    assert!(!man_str.contains("-allowProvisioningUpdates"));

    let app = tmp.path().join("Demo.app");
    let clip = app.join("AppClips/DemoClip.app");
    fs::create_dir_all(&clip).unwrap();
    fs::write(app.join("Info.plist"), b"<plist/>").unwrap();
    fs::write(app.join("Demo"), b"macho").unwrap();
    assert!(validate_archived_app_clip(&app, "DemoClip", false).is_err());

    fs::write(clip.join("Info.plist"), b"<plist/>").unwrap();
    fs::write(clip.join("DemoClip"), vec![0u8; 4096]).unwrap();
    let validated = validate_archived_app_clip(&app, "DemoClip", false).unwrap().unwrap();
    assert!(validated.within_physical_limit && validated.within_digital_limit);

    let zip_path = ios_sim_zip_path(tmp.path(), "Demo", "1.0.0");
    package_ios_sim_zip_pure_rust(&app, &zip_path).expect("pure-rust sim zip");
    let entries = read_zip_entries(&zip_path).expect("read sim zip");
    assert!(entries.iter().any(|e| e.path == "Demo.app/Info.plist"));
    assert!(entries.iter().any(|e| e.path == "Demo.app/AppClips/DemoClip.app/DemoClip"));
    assert!(build_ios_sim_zip_command(&app, &zip_path).format_redacted().contains("ditto -c -k"));

    let export_dir = tmp.path().join("ipa-out");
    fs::create_dir_all(&export_dir).unwrap();
    assert!(find_exported_ipa(&export_dir, "Demo").is_err());
    let ipa_file = export_dir.join("Demo.ipa");
    fs::write(&ipa_file, b"PK\x03\x04fake-ipa").unwrap();
    assert_eq!(find_exported_ipa(&export_dir, "Demo").unwrap(), ipa_file);

    let manifest = NvManifest::parse_toml("[app]\nname = \"Demo\"\nid = \"com.acme.demo\"\n").unwrap();
    let info = ManifestAppInfo::new("demo", "1.0.0", "demo");
    let plan = format_ios_package_plan(
        tmp.path(),
        &manifest,
        &info,
        Some(Path::new("/out/Demo.xcodeproj")),
        Some(&auto_opts),
        Some(&app),
    );
    assert!(plan.contains("xcodebuild") && plan.contains("ditto -c -k") && plan.contains(PACKAGE_ARTIFACTS_FILENAME));

    let (artifacts, manifest_path) = record_ios_package_manifest(
        tmp.path(),
        &manifest,
        &info,
        "stable",
        IosManifestInputs {
            archive_path: None,
            ipa_path: Some(&ipa_file),
            sim_zip_path: Some(&zip_path),
            signed: true,
        },
    )
    .expect("record ios manifest");
    assert_eq!(artifacts.len(), 2);
    let parsed = PackageManifest::read_file(&manifest_path).unwrap();
    assert_eq!(parsed.artifacts, artifacts);
}

#[cfg(target_os = "macos")]
#[test]
fn real_macos_pkgbuild_productbuild_lipo_and_plutil_lint() {
    use super::macos::{assemble_universal_binary, package_macos};
    use crate::build::apple::macos_bundle::run_checked;

    let tmp = tempfile::tempdir().expect("tempdir");
    let src = tmp.path().join("stub.c");
    fs::write(&src, "int main(void) { return 0; }\n").unwrap();

    // Real lipo assembly from arm64 + x86_64 slices.
    let arm64_bin = tmp.path().join("AcmeDemo-arm64");
    let x64_bin = tmp.path().join("AcmeDemo-x86_64");
    for (arch, out) in [("arm64", &arm64_bin), ("x86_64", &x64_bin)] {
        let st = std::process::Command::new("/usr/bin/clang")
            .args(["-arch", arch, "-o", out.to_str().unwrap(), src.to_str().unwrap()])
            .status()
            .expect("clang");
        assert!(st.success(), "clang -arch {arch} failed");
    }
    let fat_bin = tmp.path().join("AcmeDemo-universal");
    assemble_universal_binary(&[arm64_bin.clone(), x64_bin.clone()], &fat_bin)
        .expect("lipo universal binary");
    assert!(is_macho_universal_binary(&fat_bin));
    assert_eq!(macos_arch_label(Some(&fat_bin)), "universal");

    // Stage optional pkg scripts dir with an executable postinstall script.
    let scripts_dir = tmp.path().join("pkg-scripts");
    fs::create_dir_all(&scripts_dir).unwrap();
    let postinstall = scripts_dir.join("postinstall");
    fs::write(&postinstall, "#!/bin/sh\nexit 0\n").unwrap();
    set_mode(&postinstall, 0o755).unwrap();

    let toml = "\
[app]
name = \"Acme & Co\"
id = \"com.acme.demo\"
executable = \"AcmeDemo\"

[apple]
min_macos = \"14.2\"

[updater]
enabled = true
channel = \"stable\"
endpoints = [\"https://updates.acme.invalid/{{channel}}/latest.json\"]

[updater.pubkeys]
prod = \"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=\"

[package.macos]
formats = [\"app\", \"pkg\", \"tar.zst\"]
pkg_install_location = \"/Applications\"
pkg_scripts_dir = \"pkg-scripts\"
";
    let manifest = NvManifest::parse_toml(toml).unwrap();
    let info = ManifestAppInfo::new("acme-demo", "2.3.4", "acme_demo");
    let out_dir = tmp.path().join("dist");
    let signing = ResolvedAppleSigning {
        platform: ApplePlatform::Macos,
        mode: ResolvedAppleMode::Adhoc,
        team_id: None,
        provisioning_profile: None,
        entitlements_file: None,
        notarize: None,
    };
    // Compile real arm64 + x86_64 app dylib slices to verify universal lipo for BOTH binary & dylib.
    let dylib_src = tmp.path().join("app_lib.c");
    fs::write(&dylib_src, "int nv_app_ping(void) { return 7; }\n").unwrap();
    let arm64_dylib = tmp.path().join("libacme-arm64.dylib");
    let x64_dylib = tmp.path().join("libacme-x86_64.dylib");
    for (arch, out) in [("arm64", &arm64_dylib), ("x86_64", &x64_dylib)] {
        let st = std::process::Command::new("/usr/bin/clang")
            .args(["-dynamiclib", "-arch", arch, "-o", out.to_str().unwrap(), dylib_src.to_str().unwrap()])
            .status()
            .expect("clang dynamiclib");
        assert!(st.success(), "clang -dynamiclib -arch {arch} failed");
    }
    let bin_slices = [arm64_bin.clone(), x64_bin.clone()];
    let dylib_slices = [arm64_dylib, x64_dylib];

    let result = package_macos(&MacosPackageSpec {
        out_dir: &out_dir,
        manifest_dir: tmp.path(),
        manifest: &manifest,
        info: &info,
        shell: HostShell::Macos,
        shell_binary: &arm64_bin,
        universal_inputs: Some(&bin_slices),
        app_dylib: None,
        universal_dylib_inputs: Some(&dylib_slices),
        runtime_libs: &[],
        universal_runtime_libs: None,
        host_modules: &[],
        build_number: None,
        strip_symbols: false,
        formats: &[PackageFormat::App, PackageFormat::Pkg, PackageFormat::TarZst],
        signing: &signing,
        pkg_installer_identity: None,
        channel: "stable",
    })
    .expect("package macos universal app + dylib + pkg + tar.zst");

    // Verify embedded nv_updater_config.json inside signed .app/Contents/Resources/ and universal dylib.
    assert!(result.app_bundle.join("Contents/Resources/nv_updater_config.json").is_file());
    let bundled_dylib = result.app_bundle.join("Contents/Frameworks/libnv_app.dylib");
    assert!(is_macho_universal_binary(&bundled_dylib), "bundled dylib must be universal");

    let pkg = result.pkg_path.expect("pkg output");
    assert!(pkg.is_file());
    assert!(pkg.file_name().unwrap().to_str().unwrap().contains("-universal-unsigned.pkg"));

    let pkginfo = std::process::Command::new("installer")
        .args(["-pkginfo", "-pkg", pkg.to_str().unwrap()])
        .output()
        .expect("installer -pkginfo");
    assert!(
        pkginfo.status.success(),
        "installer -pkginfo failed: {}",
        String::from_utf8_lossy(&pkginfo.stderr)
    );

    let expanded = tmp.path().join("expanded");
    run_checked(
        "pkgutil",
        &["--expand-full".to_owned(), pkg.display().to_string(), expanded.display().to_string()],
    )
    .expect("pkgutil --expand-full");
    let dist_xml =
        fs::read_to_string(expanded.join("Distribution")).expect("Distribution in expanded pkg");
    assert!(dist_xml.contains(
        "enable_anywhere=\"false\" enable_currentUserHome=\"true\" enable_localSystem=\"true\""
    ));
    assert!(dist_xml.contains("<os-version min=\"14.2\"/>"));
    assert!(dist_xml.contains("hostArchitectures=\"arm64,x86_64\""));
    assert!(expanded.join("AcmeDemo-component.pkg/Payload/AcmeDemo.app/Contents/MacOS/AcmeDemo").is_file());
    assert!(expanded.join("AcmeDemo-component.pkg/Scripts/postinstall").is_file());

    // Verify PackageInfo records non-relocatable, strict-id, version-checked, upgrade metadata.
    let pkg_info = fs::read_to_string(expanded.join("AcmeDemo-component.pkg/PackageInfo"))
        .expect("PackageInfo in expanded pkg");
    assert!(pkg_info.contains("relocatable=\"false\""), "must set relocatable=false:\n{pkg_info}");
    assert!(pkg_info.contains("<relocate/>"), "relocate element must be empty:\n{pkg_info}");
    assert!(pkg_info.contains("<strict-identifier>"), "missing strict-identifier:\n{pkg_info}");
    assert!(pkg_info.contains("<upgrade-bundle>"), "missing upgrade-bundle:\n{pkg_info}");
    assert!(pkg_info.contains("<bundle-version>"), "missing bundle-version:\n{pkg_info}");
    assert!(pkg_info.contains("install-location=\"/Applications\""), "missing install-location:\n{pkg_info}");
    assert!(pkg_info.contains("<postinstall file=\"./postinstall\""), "missing postinstall script:\n{pkg_info}");

    // Verify ExportOptions.plist passes plutil -lint on macOS.
    let export_plist = tmp.path().join("ExportOptions.plist");
    fs::write(
        &export_plist,
        render_ios_export_options_plist(
            IosExportMethod::AppStoreConnect,
            false,
            Some("A1B2C3D4E5"),
            Some("com.acme.demo"),
            Some("UUID-1234"),
            true,
        ),
    )
    .unwrap();
    run_checked("plutil", &["-lint".to_owned(), export_plist.display().to_string()]).unwrap();

    let pkg_manifest =
        PackageManifest::read_file(&result.manifest_path).expect("read package-artifacts.json");
    assert_eq!(pkg_manifest.artifacts.len(), 3);
    assert!(pkg_manifest
        .artifacts
        .iter()
        .any(|a| a.format == PackageFormat::Pkg && a.arch == "universal" && a.size_bytes > 0 && a.sha256.len() == 64));
    assert!(pkg_manifest
        .artifacts
        .iter()
        .any(|a| a.format == PackageFormat::TarZst && a.arch == "universal" && a.size_bytes > 0));
}

#[test]
fn xcodebuild_child_env_prepends_system_bin_before_homebrew_rsync() {
    let env = xcodebuild_child_env(Some(":/opt/homebrew/bin::/usr/local/bin:/usr/bin:/bin:/opt/dev/.cargo/bin:"));
    let parts: Vec<&str> = env.get("PATH").expect("PATH must be set").split(':').collect();
    assert_eq!(parts[..4], ["/usr/bin", "/bin", "/usr/sbin", "/sbin"]);
    assert_eq!(parts[4..], ["/opt/homebrew/bin", "/usr/local/bin", "/opt/dev/.cargo/bin"]);
    assert_eq!(xcodebuild_child_env(None).get("PATH").map(String::as_str), Some("/usr/bin:/bin:/usr/sbin:/sbin"));
    assert_eq!(xcodebuild_child_env(Some("")).get("PATH").map(String::as_str), Some("/usr/bin:/bin:/usr/sbin:/sbin"));

    #[cfg(unix)]
    {
        let tmp = tempfile::tempdir().unwrap();
        let fake_bin = tmp.path().join("fake-brew-bin");
        fs::create_dir_all(&fake_bin).unwrap();
        let (fake_rsync, fake_helper) = (fake_bin.join("rsync"), fake_bin.join("nv_path_probe_tool"));
        fs::write(&fake_rsync, "#!/bin/sh\nexit 99\n").unwrap();
        fs::write(&fake_helper, "#!/bin/sh\nexit 0\n").unwrap();
        set_mode(&fake_rsync, 0o755).unwrap();
        set_mode(&fake_helper, 0o755).unwrap();

        let child_env = xcodebuild_child_env(Some(&format!("{}:/usr/bin:/bin", fake_bin.display())));
        let child_path = child_env.get("PATH").unwrap();
        let which = |name: &str| {
            let out = std::process::Command::new("sh").args(["-c", &format!("command -v {name}")]).env("PATH", child_path).output().unwrap();
            assert!(out.status.success(), "{name} lookup failed");
            String::from_utf8_lossy(&out.stdout).trim().to_owned()
        };
        if Path::new("/usr/bin/rsync").is_file() {
            assert_eq!(which("rsync"), "/usr/bin/rsync");
        }
        assert_eq!(which("nv_path_probe_tool"), fake_helper.to_string_lossy());
    }
}
