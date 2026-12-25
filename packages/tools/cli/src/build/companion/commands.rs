//! Companion-specific output-path helpers, signing-fallback resolver, Windows/Linux packaging
//! command builders, and Linux AppDir staging for `nv build --companion`.
//!
//! Apple/iOS packaging primitives (`macos_arch_label`, `is_macho_universal_binary`,
//! `parse_mobileprovision_specifier`, `render_ios_export_options_plist`, `xcodebuild` commands)
//! live in `crate::build::package::{macos, ios}`.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest, WindowsArch};

use crate::build::apple::ios_device::IosExportMethod;
use crate::build::apple::macos_bundle::set_mode;
use crate::build::artwork::linux_icon_png;
use crate::build::package::ios::{
    resolve_ios_asc_auth_key, resolve_provisioning_profile_specifier, IosArchiveSigningOptions,
};
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform, ResolvedAppleMode};
use crate::build::signing::{EnvLookup, ResolvedCommand};
use crate::build::target::ResolvedBuildPlan;
use crate::build::web_bundle::copy_file_ensuring_parent;

/// Selected iOS Companion packaging mode based on signing availability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IosCompanionPackageMode {
    /// Full signed `xcodebuild archive` + `-exportArchive` `.ipa`.
    SignedIpa(IosArchiveSigningOptions),
    /// Graceful fallback when Apple distribution signing secrets are unset.
    SimulatorZipFallback { reason: String },
}

/// Resolves whether a `--target ios --companion` build emits a signed `.ipa` or falls back to
/// an `ios-sim` `.app.zip`.
pub(crate) fn resolve_ios_companion_mode(
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
    cli_team: Option<&str>,
    env: &dyn EnvLookup,
) -> Result<IosCompanionPackageMode, String> {
    let signing = resolve_apple_signing(
        manifest,
        &plan.signing,
        cli_team,
        ApplePlatform::IosDevice,
        plan.release,
        Path::new("."),
        env,
    )?;
    if let Some(team_id) = signing.team_id {
        let code_sign_identity = match signing.mode {
            ResolvedAppleMode::Certificate { ref identity, .. } => Some(identity.clone()),
            _ => None,
        };
        let provisioning_profile_specifier =
            resolve_provisioning_profile_specifier(signing.provisioning_profile.as_deref(), env);
        let asc_auth_key = resolve_ios_asc_auth_key(env);
        let export_method = if provisioning_profile_specifier.is_some()
            || code_sign_identity.is_some()
            || asc_auth_key.is_some()
        {
            IosExportMethod::AppStoreConnect
        } else {
            IosExportMethod::Development
        };
        return Ok(IosCompanionPackageMode::SignedIpa(IosArchiveSigningOptions {
            team_id,
            export_method,
            provisioning_profile_specifier,
            code_sign_identity,
            asc_auth_key,
        }));
    }
    Ok(IosCompanionPackageMode::SimulatorZipFallback {
        reason: "no Apple Team ID / distribution signing configured; falling back to ios-sim .app.zip"
            .to_owned(),
    })
}

/// Output `.apk` path for Android Companion builds.
pub(crate) fn android_companion_apk_path(
    out_dir: &Path,
    executable: &str,
    version: &str,
    debug_fallback: bool,
) -> PathBuf {
    let suffix = if debug_fallback { "-debug" } else { "" };
    out_dir.join(format!("{executable}-v{version}{suffix}.apk"))
}

/// Output `.aab` path for signed Android Companion builds.
pub(crate) fn android_companion_aab_path(out_dir: &Path, executable: &str, version: &str) -> PathBuf {
    out_dir.join(format!("{executable}-v{version}.aab"))
}

/// Output `.msix` path for Windows Companion builds.
pub(crate) fn windows_msix_path(
    out_dir: &Path,
    executable: &str,
    version: &str,
    arch: WindowsArch,
    unsigned: bool,
) -> PathBuf {
    let suffix = if unsigned { "-unsigned" } else { "" };
    out_dir.join(format!("{executable}-v{version}-{}{suffix}.msix", arch.as_str()))
}

/// Output portable `.zip` path for Windows Companion builds.
pub(crate) fn windows_portable_zip_path(
    out_dir: &Path,
    executable: &str,
    version: &str,
    arch: WindowsArch,
) -> PathBuf {
    out_dir.join(format!("{executable}-v{version}-{}-portable.zip", arch.as_str()))
}

/// Output `.AppImage` path for Linux Companion builds.
pub(crate) fn linux_appimage_path(
    out_dir: &Path,
    executable: &str,
    version: &str,
    arch: &str,
) -> PathBuf {
    out_dir.join(format!("{executable}-v{version}-{arch}.AppImage"))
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

/// Builds the `appimagetool` command packaging a Linux AppDir into an `.AppImage`.
pub(crate) fn build_appimagetool_command(appdir: &Path, appimage_path: &Path) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("appimagetool");
    cmd.args([appdir.display().to_string(), appimage_path.display().to_string()]);
    cmd
}

/// Files staged inside a Linux Companion `AppDir` prior to invoking `appimagetool`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StagedLinuxAppDir {
    pub appdir: PathBuf,
    pub binary_path: PathBuf,
    pub apprun_path: PathBuf,
    pub desktop_path: PathBuf,
    pub root_desktop_path: PathBuf,
    pub icon_path: PathBuf,
}

/// Stages a complete freedesktop `AppDir` (`usr/bin/<exe>`, `AppRun`, `.desktop` with
/// `MimeType=x-scheme-handler/nv;`, and 256×256 icon PNG).
pub(crate) fn stage_linux_appdir(
    appdir: &Path,
    manifest_dir: &Path,
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    shell_binary: &Path,
) -> Result<StagedLinuxAppDir, String> {
    let executable = manifest.resolved_executable(info);
    let app_id = manifest.resolved_id(info);
    if appdir.exists() {
        fs::remove_dir_all(appdir)
            .map_err(|e| format!("failed to clean AppDir '{}': {e}", appdir.display()))?;
    }
    let bin_dir = appdir.join("usr/bin");
    let apps_dir = appdir.join("usr/share/applications");
    let icons_dir = appdir.join("usr/share/icons/hicolor/256x256/apps");
    for d in [&bin_dir, &apps_dir, &icons_dir] {
        fs::create_dir_all(d).map_err(|e| format!("failed to create '{}': {e}", d.display()))?;
    }

    let binary_path = bin_dir.join(&executable);
    copy_file_ensuring_parent(shell_binary, &binary_path)?;
    set_mode(&binary_path, 0o755)?;

    let apprun_path = appdir.join("AppRun");
    let exe_single_quoted = format!("'{}'", executable.replace('\'', "'\\''"));
    let apprun = format!(
        "#!/bin/sh\nset -eu\nHERE=\"$(dirname \"$(readlink -f \"$0\")\")\"\nexec \"$HERE/usr/bin/\"{exe_single_quoted} \"$@\"\n"
    );
    fs::write(&apprun_path, apprun)
        .map_err(|e| format!("failed to write '{}': {e}", apprun_path.display()))?;
    set_mode(&apprun_path, 0o755)?;

    let desktop_content = manifest.emit_linux_desktop_entry(info, &executable, &app_id);
    let desktop_name = format!("{app_id}.desktop");
    let desktop_path = apps_dir.join(&desktop_name);
    let root_desktop_path = appdir.join(&desktop_name);
    fs::write(&desktop_path, &desktop_content)
        .map_err(|e| format!("failed to write '{}': {e}", desktop_path.display()))?;
    fs::write(&root_desktop_path, &desktop_content)
        .map_err(|e| format!("failed to write '{}': {e}", root_desktop_path.display()))?;

    let icon_png_bytes = linux_icon_png(manifest_dir, &manifest.app)?;
    let icon_filename = format!("{app_id}.png");
    let icon_path = icons_dir.join(&icon_filename);
    let root_icon_path = appdir.join(&icon_filename);
    fs::write(&icon_path, &icon_png_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", icon_path.display()))?;
    fs::write(&root_icon_path, &icon_png_bytes)
        .map_err(|e| format!("failed to write '{}': {e}", root_icon_path.display()))?;

    Ok(StagedLinuxAppDir {
        appdir: appdir.to_path_buf(),
        binary_path,
        apprun_path,
        desktop_path,
        root_desktop_path,
        icon_path,
    })
}
