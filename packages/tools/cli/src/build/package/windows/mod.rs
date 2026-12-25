//! Universal Windows application packaging: `.msix` (`AppxManifest.xml` + `MakeAppx` +
//! Authenticode), `.appinstaller` XML auto-update descriptor, pure-Rust deterministic portable
//! `.zip`, and per-user / per-machine `.exe` installer generation (NSIS / Inno Setup).

pub(crate) mod installer;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest, WindowsArch};
use nativeview_codegen::xml_escape;

#[cfg(test)]
pub(crate) use installer::{render_inno_script, render_nsis_script};
pub(crate) use installer::{
    build_iscc_command, build_makensis_command, package_windows_exe_installer,
    planned_exe_installer_tool, select_exe_installer_tool, windows_exe_installer_path,
    ResolvedExeInstallerTool, WindowsExeInstallerSpec,
};
use crate::build::artwork::write_windows_logos;
use crate::build::assets_stage::{stage_assets, AssetStageSpec};
use crate::build::package::zip::write_zip_from_dir;
use crate::build::package::{resolved_artifact_stem, PackageArtifact, PackageFormat};
use crate::build::signing::windows::{
    build_windows_sign_commands, planned_windows_tool, sign_windows_artifacts,
    ResolvedWindowsSigning,
};
use crate::build::signing::{find_tool_on_path, run_resolved_command, ResolvedCommand};
use crate::build::web_bundle::copy_file_ensuring_parent;
use crate::cargo_env::AppContext;

/// Canonical filename for the MSIX package manifest.
pub(crate) const WINDOWS_MANIFEST_FILENAME: &str = "AppxManifest.xml";
/// Default `HoursBetweenUpdateChecks` emitted in `.appinstaller` XML when unset.
pub(crate) const DEFAULT_APPINSTALLER_CHECK_HOURS: u32 = 24;

/// Resolved MSIX `<Identity>` tuple matching `AppxManifest.xml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsPackageIdentity {
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub arch: WindowsArch,
}

/// Validated inputs for `.appinstaller` XML generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppInstallerSpec {
    pub appinstaller_uri: String,
    pub package_uri: String,
    pub identity: WindowsPackageIdentity,
    pub hours_between_update_checks: u32,
    pub show_prompt: bool,
    pub update_blocks_activation: bool,
}

/// Inputs for universal Windows packaging (`nv package -t windows` and `nv build --companion`).
pub(crate) struct WindowsPackageSpec<'a> {
    pub out_dir: &'a Path,
    pub manifest_dir: &'a Path,
    pub manifest: &'a NvManifest,
    pub info: &'a ManifestAppInfo,
    pub shell_binary: &'a Path,
    pub app_dylib: Option<&'a Path>,
    pub a11y_dll: Option<&'a Path>,
    pub extra_files: &'a [PathBuf],
    pub arch: WindowsArch,
    pub formats: &'a [PackageFormat],
    pub signing: &'a ResolvedWindowsSigning,
    pub include_assets: bool,
}

/// Packaged Windows outputs produced by [`package_windows_app`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsPackageOutput {
    pub stage_dir: PathBuf,
    pub artifacts: Vec<PackageArtifact>,
    pub signed: bool,
    pub signing_summary: String,
    pub notes: Vec<String>,
}

/// Output `.msix` path for Windows packaging.
pub(crate) fn windows_msix_path(
    out_dir: &Path,
    stem: &str,
    version: &str,
    arch: WindowsArch,
    unsigned: bool,
) -> PathBuf {
    let suffix = if unsigned { "-unsigned" } else { "" };
    out_dir.join(format!("{stem}-v{version}-{}{suffix}.msix", arch.as_str()))
}

/// Output portable `.zip` path for Windows packaging.
pub(crate) fn windows_portable_zip_path(
    out_dir: &Path,
    stem: &str,
    version: &str,
    arch: WindowsArch,
) -> PathBuf {
    out_dir.join(format!("{stem}-v{version}-{}-portable.zip", arch.as_str()))
}

/// Output `.appinstaller` path for Windows MSIX auto-updates.
pub(crate) fn windows_appinstaller_path(
    out_dir: &Path,
    stem: &str,
    manifest: &NvManifest,
) -> PathBuf {
    if let Some(uri) = manifest.package.windows.appinstaller_uri.as_deref()
        && let Some(file) = uri.rsplit('/').next()
        && file.ends_with(".appinstaller")
        && !file.contains(['?', '#', '\\'])
    {
        return out_dir.join(file);
    }
    out_dir.join(format!("{stem}.appinstaller"))
}

/// Builds the `MakeAppx pack` command packaging a staged Windows MSIX directory.
pub(crate) fn build_makeappx_command(stage_dir: &Path, msix_path: &Path) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("MakeAppx");
    cmd.args([
        "pack",
        "/d",
        &stage_dir.display().to_string(),
        "/p",
        &msix_path.display().to_string(),
        "/o",
    ]);
    cmd
}

/// Writes `AppxManifest.xml` and the logo PNGs it references next to the staged shell, so
/// `MakeAppx pack /d <stage_dir>` (or `Add-AppxPackage -Register`) can package the app as MSIX.
pub(crate) fn stage_windows_package_manifest_for_arch(
    manifest: &NvManifest,
    manifest_dir: &Path,
    info: &ManifestAppInfo,
    executable: &str,
    arch: WindowsArch,
    stage_dir: &Path,
) -> Result<WindowsArch, String> {
    let path = stage_dir.join(WINDOWS_MANIFEST_FILENAME);
    fs::write(&path, manifest.emit_windows_appxmanifest(info, executable, arch))
        .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
    write_windows_logos(manifest_dir, &manifest.app, stage_dir)?;
    Ok(arch)
}

/// Host-architecture wrapper around [`stage_windows_package_manifest_for_arch`].
pub(crate) fn stage_windows_package_manifest(
    manifest: &NvManifest,
    app: &AppContext,
    shell_name: &OsStr,
    out_dir: &Path,
) -> Result<WindowsArch, String> {
    let executable = shell_name
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 shell name '{}'", shell_name.display()))?;
    let arch = WindowsArch::from_rust_arch(env::consts::ARCH).ok_or_else(|| {
        format!("MSIX packages do not support the '{}' architecture", env::consts::ARCH)
    })?;
    stage_windows_package_manifest_for_arch(
        manifest,
        &app.manifest_dir,
        &app.manifest_app_info(),
        executable,
        arch,
        out_dir,
    )
}

fn xml_unescape(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn extract_xml_attr(element: &str, attr_name: &str) -> Option<String> {
    let needle = format!("{attr_name}=\"");
    let (_, rest) = element.split_once(&needle)?;
    let (val, _) = rest.split_once('"')?;
    Some(xml_unescape(val))
}

/// Resolves the exact MSIX `<Identity>` fields (`Name`, `Publisher`, `Version`, `Arch`)
/// single-sourced directly from `NvManifest::emit_windows_appxmanifest`.
pub(crate) fn resolve_windows_identity(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    arch: WindowsArch,
) -> Result<WindowsPackageIdentity, String> {
    let appx = manifest.emit_windows_appxmanifest(info, "app.exe", arch);
    let identity_line = appx
        .lines()
        .find(|l| l.trim_start().starts_with("<Identity "))
        .ok_or_else(|| "internal error: AppxManifest.xml missing <Identity> element".to_owned())?;
    let name = extract_xml_attr(identity_line, "Name")
        .ok_or_else(|| "internal error: <Identity> missing Name attribute".to_owned())?;
    let publisher = extract_xml_attr(identity_line, "Publisher")
        .ok_or_else(|| "internal error: <Identity> missing Publisher attribute".to_owned())?;
    let version = extract_xml_attr(identity_line, "Version")
        .ok_or_else(|| "internal error: <Identity> missing Version attribute".to_owned())?;
    Ok(WindowsPackageIdentity { name, publisher, version, arch })
}

fn validate_http_uri(field: &str, raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let rest = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .ok_or_else(|| {
            format!("invalid {field} '{trimmed}' (expected https:// or http:// URL)")
        })?;
    if rest.is_empty()
        || rest.starts_with('/')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!(
            "invalid {field} '{trimmed}' (must include a host and contain no whitespace or control characters)"
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_four_part_version(version: &str) -> Result<(), String> {
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 4
        || parts.iter().any(|p| {
            p.is_empty()
                || !p.bytes().all(|b| b.is_ascii_digit())
                || p.parse::<u16>().is_err()
        })
    {
        return Err(format!(
            "invalid Windows MSIX/AppInstaller version '{version}' (expected 4-part u16 version like '1.2.3.0')"
        ));
    }
    Ok(())
}

impl AppInstallerSpec {
    /// Resolves an [`AppInstallerSpec`] from `nativeview.toml` (`[package.windows]` + `[windows]`),
    /// allowing optional CLI/release URI overrides.
    pub(crate) fn from_manifest(
        manifest: &NvManifest,
        info: &ManifestAppInfo,
        arch: WindowsArch,
        appinstaller_uri_override: Option<&str>,
        package_uri_override: Option<&str>,
    ) -> Result<Self, String> {
        let appinstaller_uri = appinstaller_uri_override
            .or(manifest.package.windows.appinstaller_uri.as_deref())
            .ok_or_else(|| {
                "Windows .appinstaller generation requires [package.windows].appinstaller_uri"
                    .to_owned()
            })?;
        let package_uri = package_uri_override
            .or(manifest.package.windows.appinstaller_msix_uri.as_deref())
            .ok_or_else(|| {
                "Windows .appinstaller generation requires [package.windows].appinstaller_msix_uri"
                    .to_owned()
            })?;
        let hours = manifest
            .package
            .windows
            .appinstaller_hours_between_checks
            .unwrap_or(DEFAULT_APPINSTALLER_CHECK_HOURS);
        let identity = resolve_windows_identity(manifest, info, arch)?;
        Ok(Self {
            appinstaller_uri: appinstaller_uri.to_owned(),
            package_uri: package_uri.to_owned(),
            identity,
            hours_between_update_checks: hours,
            show_prompt: false,
            update_blocks_activation: false,
        })
    }
}

/// Emits a validated, strictly XML-escaped MSIX `.appinstaller` XML document.
pub(crate) fn emit_appinstaller_xml(spec: &AppInstallerSpec) -> Result<String, String> {
    let uri = validate_http_uri("appinstaller_uri", &spec.appinstaller_uri)?;
    let pkg_uri = validate_http_uri("appinstaller_package_uri", &spec.package_uri)?;
    validate_four_part_version(&spec.identity.version)?;
    let id_name = spec.identity.name.trim();
    if id_name.is_empty() || id_name.chars().any(char::is_control) {
        return Err("invalid MSIX Identity Name for .appinstaller XML".to_owned());
    }
    let publisher = spec.identity.publisher.trim();
    if !publisher.starts_with("CN=")
        || publisher.len() <= 3
        || publisher.chars().any(char::is_control)
    {
        return Err(format!(
            "invalid MSIX Identity Publisher '{publisher}' for .appinstaller XML (expected 'CN=...')"
        ));
    }
    if spec.hours_between_update_checks > 255 {
        return Err(format!(
            "invalid appinstaller_hours_between_checks {} (MSIX schema requires 0..=255)",
            spec.hours_between_update_checks
        ));
    }
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n\
         <AppInstaller\n\
         \x20 xmlns=\"http://schemas.microsoft.com/appx/appinstaller/2018\"\n\
         \x20 Version=\"{version}\"\n\
         \x20 Uri=\"{uri}\">\n\
         \x20 <MainPackage\n\
         \x20   Name=\"{name}\"\n\
         \x20   Publisher=\"{publisher}\"\n\
         \x20   Version=\"{version}\"\n\
         \x20   ProcessorArchitecture=\"{arch}\"\n\
         \x20   Uri=\"{pkg_uri}\" />\n\
         \x20 <UpdateSettings>\n\
         \x20   <OnLaunch HoursBetweenUpdateChecks=\"{hours}\" ShowPrompt=\"{show_prompt}\" UpdateBlocksActivation=\"{blocks}\" />\n\
         \x20 </UpdateSettings>\n\
         </AppInstaller>\n",
        version = xml_escape(&spec.identity.version),
        uri = xml_escape(&uri),
        name = xml_escape(id_name),
        publisher = xml_escape(publisher),
        arch = spec.identity.arch.as_str(),
        pkg_uri = xml_escape(&pkg_uri),
        hours = spec.hours_between_update_checks,
        show_prompt = if spec.show_prompt { "true" } else { "false" },
        blocks = if spec.update_blocks_activation { "true" } else { "false" },
    ))
}

/// Stages a Windows app binary, optional `app_dylib`, optional `a11y_dll`, extra files, and
/// optional `[assets]` into `stage_dir`, returning the list of PE binaries eligible for signing.
pub(crate) fn stage_windows_app_dir(
    stage_dir: &Path,
    spec: &WindowsPackageSpec<'_>,
) -> Result<(String, Vec<PathBuf>), String> {
    let executable = spec.manifest.resolved_executable(spec.info);
    let exe_filename = if executable.to_ascii_lowercase().ends_with(".exe") {
        executable
    } else {
        format!("{executable}.exe")
    };
    if stage_dir.exists() {
        fs::remove_dir_all(stage_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", stage_dir.display()))?;
    }
    fs::create_dir_all(stage_dir)
        .map_err(|e| format!("failed to create '{}': {e}", stage_dir.display()))?;

    let staged_exe = stage_dir.join(&exe_filename);
    copy_file_ensuring_parent(spec.shell_binary, &staged_exe)?;
    let mut to_sign = vec![staged_exe];

    for extra in [spec.app_dylib, spec.a11y_dll].into_iter().flatten() {
        if let Some(name) = extra.file_name() {
            let dst = stage_dir.join(name);
            copy_file_ensuring_parent(extra, &dst)?;
            to_sign.push(dst);
        }
    }
    for extra in spec.extra_files {
        if let Some(name) = extra.file_name() {
            let dst = stage_dir.join(name);
            copy_file_ensuring_parent(extra, &dst)?;
        }
    }
    if spec.include_assets {
        stage_assets(&AssetStageSpec {
            manifest_dir: spec.manifest_dir,
            bundle_root: stage_dir,
            cdn_out_dir: spec.out_dir,
            assets: &spec.manifest.assets,
            bundle_is_assets_dir: false,
        })?;
    }
    Ok((exe_filename, to_sign))
}

/// Universal Windows packager producing any requested combination of `.msix`, `.appinstaller`,
/// pure-Rust deterministic portable `.zip`, and `.exe` installer (NSIS / Inno Setup).
pub(crate) fn package_windows_app(
    spec: &WindowsPackageSpec<'_>,
) -> Result<WindowsPackageOutput, String> {
    let stem = resolved_artifact_stem(spec.manifest, spec.info);
    let stage_dir = spec.out_dir.join("msix-stage");
    let (exe_filename, to_sign) = stage_windows_app_dir(&stage_dir, spec)?;

    let wants_msix = spec.formats.contains(&PackageFormat::Msix);
    let wants_appinstaller = spec.formats.contains(&PackageFormat::AppInstaller);
    let wants_zip = spec.formats.contains(&PackageFormat::Zip);
    let wants_exe = spec.formats.contains(&PackageFormat::ExeInstaller);

    if wants_msix || wants_zip {
        stage_windows_package_manifest_for_arch(
            spec.manifest,
            spec.manifest_dir,
            spec.info,
            &exe_filename,
            spec.arch,
            &stage_dir,
        )?;
    }

    let signed = !matches!(spec.signing, ResolvedWindowsSigning::Disabled);
    if signed {
        sign_windows_artifacts(spec.signing, &to_sign, spec.out_dir)?;
    }

    let mut artifacts = Vec::new();
    let mut notes = Vec::new();
    let mut signing_summary = spec.signing.mode_summary();

    if wants_msix {
        let msix_path =
            windows_msix_path(spec.out_dir, &stem, &spec.info.package_version, spec.arch, !signed);
        if find_tool_on_path("MakeAppx").is_some() {
            run_resolved_command(&build_makeappx_command(&stage_dir, &msix_path), &BTreeMap::new())?;
            if !msix_path.is_file() {
                return Err(format!(
                    "MakeAppx pack succeeded but '{}' was not found",
                    msix_path.display()
                ));
            }
            if signed {
                sign_windows_artifacts(spec.signing, std::slice::from_ref(&msix_path), spec.out_dir)?;
            }
            artifacts.push(PackageArtifact::from_file(
                PackageFormat::Msix,
                "windows",
                spec.arch.as_str(),
                &msix_path,
                signed,
                None,
                Some("application/msix"),
            )?);
        } else if wants_zip || wants_exe {
            eprintln!(
                "warning: MakeAppx not found on PATH; skipped .msix packaging and emitted remaining Windows formats"
            );
            signing_summary = format!("{signing_summary} (MakeAppx not on PATH; .msix skipped)");
            notes.push("MakeAppx not found on PATH; .msix skipped".to_owned());
        } else {
            return Err(
                "MakeAppx not found on PATH; install the Windows SDK or add Windows Kits\\10\\bin\\<version>\\x64 to PATH"
                    .to_owned(),
            );
        }
    }

    if wants_appinstaller {
        let ai_spec =
            AppInstallerSpec::from_manifest(spec.manifest, spec.info, spec.arch, None, None)?;
        let xml = emit_appinstaller_xml(&ai_spec)?;
        let ai_path = windows_appinstaller_path(spec.out_dir, &stem, spec.manifest);
        if let Some(parent) = ai_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::write(&ai_path, xml)
            .map_err(|e| format!("failed to write '{}': {e}", ai_path.display()))?;
        artifacts.push(PackageArtifact::from_file(
            PackageFormat::AppInstaller,
            "windows",
            spec.arch.as_str(),
            &ai_path,
            false,
            None,
            Some("application/appinstaller"),
        )?);
    }

    if wants_zip {
        let zip_path =
            windows_portable_zip_path(spec.out_dir, &stem, &spec.info.package_version, spec.arch);
        write_zip_from_dir(&stage_dir, &zip_path)?;
        artifacts.push(PackageArtifact::from_file(
            PackageFormat::Zip,
            "windows",
            spec.arch.as_str(),
            &zip_path,
            signed,
            None,
            Some("application/zip"),
        )?);
    }

    if wants_exe {
        let tool = select_exe_installer_tool(spec.manifest.package.windows.installer_tool, |bin| {
            find_tool_on_path(bin).is_some()
        })?;
        let exe_path = windows_exe_installer_path(
            spec.out_dir,
            &stem,
            &spec.info.package_version,
            spec.arch,
            !signed,
        );
        let publisher = spec
            .manifest
            .windows
            .publisher_display_name
            .clone()
            .unwrap_or_else(|| spec.manifest.resolved_name(spec.info));
        let license_path = spec
            .manifest
            .package
            .windows
            .license
            .as_deref()
            .map(|rel| spec.manifest_dir.join(rel));
        let exe_spec = WindowsExeInstallerSpec {
            app_name: spec.manifest.resolved_name(spec.info),
            app_id: spec.manifest.resolved_id(spec.info),
            publisher,
            version: spec.info.package_version.clone(),
            exe_filename,
            arch: spec.arch,
            stage_dir: stage_dir.clone(),
            output_exe: exe_path,
            scope: spec.manifest.package.windows.installer_scope,
            tool,
            license_path,
        };
        let work_dir = spec.out_dir.join(".exe-installer-work");
        let (artifact, _script_path) =
            package_windows_exe_installer(&exe_spec, &work_dir, spec.signing)?;
        artifacts.push(artifact);
    }

    Ok(WindowsPackageOutput { stage_dir, artifacts, signed, signing_summary, notes })
}

/// Deterministic `--dry-run` plan formatter for universal Windows packaging.
pub(crate) fn format_windows_package_plan(
    out_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    arch: WindowsArch,
    formats: &[PackageFormat],
    signing: &ResolvedWindowsSigning,
) -> Result<String, String> {
    let stem = resolved_artifact_stem(manifest, info);
    let unsigned = matches!(signing, ResolvedWindowsSigning::Disabled);
    let stage_dir = out_dir.join("msix-stage");
    let mut out = format!(
        "Windows Packaging Plan ({}, arch={})\n\
         \x20 stage    {}\n\
         \x20 signing  {}\n",
        manifest.resolved_name(info),
        arch.as_str(),
        stage_dir.display(),
        signing.mode_summary(),
    );

    if formats.contains(&PackageFormat::Msix) {
        let msix = windows_msix_path(out_dir, &stem, &info.package_version, arch, unsigned);
        out.push_str(&format!(
            "  msix     {}\n  cmd      {}\n",
            msix.display(),
            build_makeappx_command(&stage_dir, &msix).format_redacted(),
        ));
    }
    if formats.contains(&PackageFormat::AppInstaller) {
        let ai = windows_appinstaller_path(out_dir, &stem, manifest);
        let uri = manifest
            .package
            .windows
            .appinstaller_uri
            .as_deref()
            .unwrap_or("<unset: [package.windows].appinstaller_uri>");
        out.push_str(&format!("  appinst  {} (uri={uri})\n", ai.display()));
    }
    if formats.contains(&PackageFormat::Zip) {
        let zip = windows_portable_zip_path(out_dir, &stem, &info.package_version, arch);
        out.push_str(&format!("  zip      {} (pure-Rust deterministic ZIP)\n", zip.display()));
    }
    if formats.contains(&PackageFormat::ExeInstaller) {
        let tool = planned_exe_installer_tool(manifest.package.windows.installer_tool);
        let exe = windows_exe_installer_path(out_dir, &stem, &info.package_version, arch, unsigned);
        let script = out_dir
            .join(".exe-installer-work")
            .join(format!("installer.{}", tool.script_extension()));
        let cmd = match tool {
            ResolvedExeInstallerTool::Nsis => build_makensis_command(&script),
            ResolvedExeInstallerTool::Inno => build_iscc_command(&script),
        };
        out.push_str(&format!(
            "  exe      {} (tool={}, scope={})\n  cmd      {}\n",
            exe.display(),
            tool.label(),
            manifest.package.windows.installer_scope.as_str(),
            cmd.format_redacted(),
        ));
    }
    if let ResolvedWindowsSigning::Authenticode(cfg) = signing {
        let tool = planned_windows_tool(cfg);
        let sample = windows_msix_path(out_dir, &stem, &info.package_version, arch, false);
        let staged_out = sample.with_extension("msix.signed-tmp");
        for cmd in build_windows_sign_commands(cfg, tool, &sample, &staged_out, None)? {
            out.push_str(&format!("  sign     {}\n", cmd.format_redacted()));
        }
    }
    Ok(out)
}
