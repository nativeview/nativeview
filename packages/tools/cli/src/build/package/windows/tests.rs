use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{
    ManifestAppInfo, NvManifest, WindowsArch, WindowsInstallerScope, WindowsInstallerTool,
};

use super::*;
use crate::build::package::zip::read_zip_entries;
use crate::build::signing::windows::ResolvedWindowsSigning;

fn sample_manifest() -> NvManifest {
    NvManifest::parse_toml(
        r#"
[app]
name = "Acme Studio & Co"
id = "com.acme.studio"
executable = "AcmeStudio"

[windows]
publisher = "CN=Acme & Sons Ltd, O=Acme, C=US"
publisher_display_name = "Acme & Sons"

[package.windows]
formats = ["msix", "appinstaller", "zip", "exe"]
appinstaller_uri = "https://updates.example.com/windows/AcmeStudio.appinstaller"
appinstaller_msix_uri = "https://updates.example.com/windows/AcmeStudio-v1.4.0-x64.msix"
appinstaller_hours_between_checks = 12
installer_tool = "nsis"
installer_scope = "per-user"
license = "LICENSE.txt"
"#,
    )
    .expect("parse manifest")
}

#[test]
fn appinstaller_xml_validates_escapes_and_parses_cleanly() {
    let manifest = sample_manifest();
    let info = ManifestAppInfo::new("acme-studio", "1.4.0-beta.2", "acme_studio");
    let spec = AppInstallerSpec::from_manifest(&manifest, &info, WindowsArch::X64, None, None)
        .expect("appinstaller spec");
    assert_eq!(spec.identity.name, "com.acme.studio");
    assert_eq!(spec.identity.publisher, "CN=Acme & Sons Ltd, O=Acme, C=US");
    assert_eq!(spec.identity.version, "1.4.0.0");
    assert_eq!(spec.hours_between_update_checks, 12);

    let xml = emit_appinstaller_xml(&spec).expect("emit appinstaller xml");
    assert!(xml.contains("CN=Acme &amp; Sons Ltd, O=Acme, C=US"));
    assert!(xml.contains("HoursBetweenUpdateChecks=\"12\""));

    let doc = roxmltree::Document::parse(&xml).expect("valid XML");
    let root = doc.root_element();
    assert_eq!(root.tag_name().name(), "AppInstaller");
    assert_eq!(root.attribute("Version"), Some("1.4.0.0"));
    assert_eq!(
        root.attribute("Uri"),
        Some("https://updates.example.com/windows/AcmeStudio.appinstaller")
    );
    let main_pkg = doc
        .descendants()
        .find(|n| n.has_tag_name("MainPackage"))
        .expect("MainPackage");
    assert_eq!(main_pkg.attribute("Name"), Some("com.acme.studio"));
    assert_eq!(main_pkg.attribute("Publisher"), Some("CN=Acme & Sons Ltd, O=Acme, C=US"));
    assert_eq!(main_pkg.attribute("ProcessorArchitecture"), Some("x64"));
    assert_eq!(
        main_pkg.attribute("Uri"),
        Some("https://updates.example.com/windows/AcmeStudio-v1.4.0-x64.msix")
    );

    let mut bad_hours = spec.clone();
    bad_hours.hours_between_update_checks = 256;
    assert!(emit_appinstaller_xml(&bad_hours).is_err());

    let mut bad_uri = spec.clone();
    bad_uri.appinstaller_uri = "ftp://example.com/app.appinstaller".to_owned();
    assert!(emit_appinstaller_xml(&bad_uri).is_err());

    let mut bad_ver = spec.clone();
    bad_ver.identity.version = "1.2.3".to_owned();
    assert!(emit_appinstaller_xml(&bad_ver).is_err());

    let mut bad_pub = spec;
    bad_pub.identity.publisher = "Acme Corp".to_owned();
    assert!(emit_appinstaller_xml(&bad_pub).is_err());
}

#[test]
fn nsis_and_inno_scripts_honor_scope_shortcuts_arp_registry_and_license() {
    let base_spec = WindowsExeInstallerSpec {
        app_name: "Acme Studio $Pro".to_owned(),
        app_id: "com.acme.studio".to_owned(),
        publisher: "Acme & Sons".to_owned(),
        version: "1.4.0".to_owned(),
        exe_filename: "AcmeStudio.exe".to_owned(),
        arch: WindowsArch::X64,
        stage_dir: PathBuf::from("/tmp/stage"),
        output_exe: PathBuf::from("/tmp/out/AcmeStudio-v1.4.0-x64-setup.exe"),
        scope: WindowsInstallerScope::PerUser,
        tool: ResolvedExeInstallerTool::Nsis,
        license_path: Some(PathBuf::from("/tmp/LICENSE.txt")),
    };

    let nsis_user = render_nsis_script(&base_spec).expect("nsis user");
    assert!(nsis_user.contains("RequestExecutionLevel user"));
    assert!(nsis_user.contains("InstallDir \"$LOCALAPPDATA\\Programs\\Acme Studio $$Pro\""));
    assert!(nsis_user.contains("SetShellVarContext current"));
    assert!(nsis_user.contains("WriteRegStr HKCU \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\com.acme.studio\" \"DisplayName\""));
    assert!(nsis_user.contains("WriteRegDWORD HKCU \"Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\com.acme.studio\" \"NoModify\" 1"));
    assert!(nsis_user.contains("CreateShortcut \"$DESKTOP\\Acme Studio $$Pro.lnk\""));
    assert!(nsis_user.contains("CreateShortcut \"$SMPROGRAMS\\Acme Studio $$Pro\\Acme Studio $$Pro.lnk\""));
    assert!(nsis_user.contains("!insertmacro MUI_PAGE_LICENSE \"\\tmp\\LICENSE.txt\""));
    assert!(!nsis_user.contains("RMDir /r \"$INSTDIR\""), "NSIS must never blindly RMDir /r $INSTDIR");
    assert!(nsis_user.contains("Delete \"$INSTDIR\\AcmeStudio.exe\""));
    assert!(nsis_user.contains("Delete \"$INSTDIR\\Uninstall.exe\""));
    assert!(nsis_user.contains("RMDir \"$INSTDIR\"\n"));

    let mut machine_spec = base_spec.clone();
    machine_spec.scope = WindowsInstallerScope::PerMachine;
    machine_spec.license_path = None;
    let nsis_machine = render_nsis_script(&machine_spec).expect("nsis machine");
    assert!(nsis_machine.contains("RequestExecutionLevel admin"));
    assert!(nsis_machine.contains("InstallDir \"$PROGRAMFILES64\\Acme Studio $$Pro\""));
    assert!(nsis_machine.contains("SetShellVarContext all"));
    assert!(nsis_machine.contains("WriteRegStr HKLM "));
    assert!(!nsis_machine.contains("MUI_PAGE_LICENSE"));

    // Verify tracked-file uninstall and sanitized `.lnk` names when stage_dir has nested assets
    // and app_name contains Windows-illegal filename characters (`:`, `/`, `,`, `}`).
    let tmp = tempfile::tempdir().expect("tempdir");
    let stage = tmp.path().join("stage");
    fs::create_dir_all(stage.join("assets/icons")).unwrap();
    fs::write(stage.join("AcmeStudio.exe"), b"MZ").unwrap();
    fs::write(stage.join("assets/icons/logo.png"), b"png").unwrap();

    let tricky_spec = WindowsExeInstallerSpec {
        app_name: "Acme: Pro, {v2} 100%/Fast".to_owned(),
        app_id: "com.acme.studio".to_owned(),
        stage_dir: stage,
        output_exe: tmp.path().join("out/Acme\"Setup.exe"),
        ..base_spec.clone()
    };
    let nsis_tricky = render_nsis_script(&tricky_spec).expect("nsis tricky");
    assert!(nsis_tricky.contains("CreateShortcut \"$DESKTOP\\Acme Pro, {v2} 100%Fast.lnk\""), "{nsis_tricky}");
    assert!(nsis_tricky.contains("Delete \"$INSTDIR\\assets\\icons\\logo.png\""));
    assert!(nsis_tricky.contains("RMDir \"$INSTDIR\\assets\\icons\"\n  RMDir \"$INSTDIR\\assets\"\n  RMDir \"$INSTDIR\""));
    assert!(!nsis_tricky.contains("RMDir /r"));

    // Invalid app_id with backslash or control chars must be rejected by both NSIS and Inno.
    let bad_id_spec = WindowsExeInstallerSpec {
        app_id: "com.acme\\..\\Other".to_owned(),
        ..base_spec.clone()
    };
    assert!(render_nsis_script(&bad_id_spec).is_err());
    assert!(render_inno_script(&bad_id_spec).is_err());

    let mut inno_user_spec = base_spec.clone();
    inno_user_spec.tool = ResolvedExeInstallerTool::Inno;
    let inno_user = render_inno_script(&inno_user_spec).expect("inno user");
    assert!(inno_user.contains("AppId={{com.acme.studio}\n"), "Inno AppId must have single trailing }}:\n{inno_user}");
    assert!(!inno_user.contains("AppId={{com.acme.studio}}"));
    assert!(inno_user.contains("PrivilegesRequired=lowest"));
    assert!(inno_user.contains("DefaultDirName={localappdata}\\Programs\\Acme Studio $Pro"));
    assert!(inno_user.contains("ArchitecturesAllowed=x64compatible"));
    assert!(inno_user.contains("ArchitecturesInstallIn64BitMode=x64compatible"));
    assert!(inno_user.contains("LicenseFile=\\tmp\\LICENSE.txt"));
    assert!(inno_user.contains("Name: \"{autodesktop}\\Acme Studio $Pro\""));
    assert!(inno_user.contains("Name: \"{group}\\Acme Studio $Pro\""));
    assert!(inno_user.contains("UninstallDisplayIcon={app}\\AcmeStudio.exe"));

    let inno_tricky = render_inno_script(&tricky_spec).expect("inno tricky");
    assert!(
        inno_tricky.contains("{cm:LaunchProgram,Acme: Pro%, {{v2%} 100%%/Fast}"),
        "Inno cm:LaunchProgram must escape ',', '}}', and '%':\n{inno_tricky}"
    );
    assert!(inno_tricky.contains("OutputBaseFilename=Acme\"\"Setup\n"), "{inno_tricky}");

    let mut inno_arm = inno_user_spec;
    inno_arm.scope = WindowsInstallerScope::PerMachine;
    inno_arm.arch = WindowsArch::Arm64;
    inno_arm.license_path = None;
    let inno_arm_str = render_inno_script(&inno_arm).expect("inno arm");
    assert!(inno_arm_str.contains("PrivilegesRequired=admin"));
    assert!(inno_arm_str.contains("DefaultDirName={autopf}\\Acme Studio $Pro"));
    assert!(inno_arm_str.contains("ArchitecturesAllowed=arm64"));
    assert!(!inno_arm_str.contains("LicenseFile="));

    assert_eq!(
        select_exe_installer_tool(WindowsInstallerTool::Auto, |b| b == "iscc").unwrap(),
        ResolvedExeInstallerTool::Inno
    );
    assert_eq!(
        select_exe_installer_tool(WindowsInstallerTool::Auto, |b| b == "makensis" || b == "iscc")
            .unwrap(),
        ResolvedExeInstallerTool::Nsis
    );
    assert!(select_exe_installer_tool(WindowsInstallerTool::Nsis, |_| false).is_err());
}

#[test]
fn pure_rust_windows_portable_zip_and_appinstaller_package_cross_platform() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let manifest_dir = tmp.path().join("app");
    let out_dir = tmp.path().join("out");
    fs::create_dir_all(&manifest_dir).unwrap();
    let fake_exe = tmp.path().join("nv_windows_shell.exe");
    let fake_dll = tmp.path().join("nativeview_accessibility_windows.dll");
    fs::write(&fake_exe, b"MZfake-pe-shell").unwrap();
    fs::write(&fake_dll, b"MZfake-a11y-dll").unwrap();

    let manifest = sample_manifest();
    let info = ManifestAppInfo::new("acme-studio", "1.4.0", "acme_studio");
    let output = package_windows_app(&WindowsPackageSpec {
        out_dir: &out_dir,
        manifest_dir: &manifest_dir,
        manifest: &manifest,
        info: &info,
        shell_binary: &fake_exe,
        app_dylib: None,
        a11y_dll: Some(&fake_dll),
        runtime_libs: &[],
        host_modules: &[],
        extra_files: &[],
        arch: WindowsArch::X64,
        formats: &[PackageFormat::Zip, PackageFormat::AppInstaller],
        signing: &ResolvedWindowsSigning::Disabled,
        include_assets: false,
    })
    .expect("package windows zip + appinstaller");

    assert_eq!(output.artifacts.len(), 2);
    let ai = output
        .artifacts
        .iter()
        .find(|a| a.format == PackageFormat::AppInstaller)
        .expect("appinstaller artifact");
    assert_eq!(ai.filename, "AcmeStudio.appinstaller");
    assert!(ai.path.is_file());
    assert_eq!(ai.sha256.len(), 64);

    let zip = output
        .artifacts
        .iter()
        .find(|a| a.format == PackageFormat::Zip)
        .expect("zip artifact");
    assert_eq!(zip.filename, "AcmeStudio-v1.4.0-x64-portable.zip");
    assert!(zip.path.is_file());
    let entries = read_zip_entries(&zip.path).expect("read pure-Rust zip");
    let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
    assert!(paths.contains(&"AcmeStudio.exe"), "paths: {paths:?}");
    assert!(paths.contains(&".nv-install-root"), "paths: {paths:?}");
    assert!(paths.contains(&"nativeview_accessibility_windows.dll"), "paths: {paths:?}");
    assert!(paths.contains(&"AppxManifest.xml"), "paths: {paths:?}");

    // Verify MsixPackageIdentity maps 1:1 from resolved AppxManifest.xml identity.
    let msix_id = resolve_windows_identity(&manifest, &info, WindowsArch::X64)
        .expect("resolve identity")
        .into_msix_identity();
    assert_eq!(msix_id.name, "com.acme.studio");
    assert_eq!(msix_id.publisher, "CN=Acme & Sons Ltd, O=Acme, C=US");
    assert_eq!(msix_id.version, "1.4.0.0");
    assert_eq!(msix_id.processor_arch, "x64");

    let plan = format_windows_package_plan(
        Path::new("/tmp/win-out"),
        &manifest,
        &info,
        WindowsArch::X64,
        &[
            PackageFormat::Msix,
            PackageFormat::AppInstaller,
            PackageFormat::Zip,
            PackageFormat::ExeInstaller,
        ],
        &ResolvedWindowsSigning::Disabled,
    )
    .expect("format plan");
    assert!(plan.contains("MakeAppx pack"));
    assert!(plan.contains("AcmeStudio.appinstaller"));
    assert!(plan.contains("pure-Rust deterministic ZIP"));
    assert!(plan.contains("makensis"));
    assert!(plan.contains("scope=per-user"));
}
