//! Pure output-path helpers, packaging command builders, iOS ExportOptions.plist rendering,
//! signing-fallback resolvers, and Linux AppDir staging for `nv build --companion`.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest, WindowsArch};
use nativeview_codegen::xml_escape;

use crate::build::apple::macos_bundle::set_mode;
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform, ResolvedAppleMode};
use crate::build::signing::{EnvLookup, ResolvedCommand};
use crate::build::splash_assets::{rasterize_splash_image, SplashImageFormat};
use crate::build::target::ResolvedBuildPlan;
use crate::build::web_bundle::copy_file_ensuring_parent;

/// Selected iOS Companion packaging mode based on signing availability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IosCompanionPackageMode {
    /// Full signed `xcodebuild archive` + `-exportArchive` `.ipa`.
    SignedIpa { team_id: String, export_method: &'static str },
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
        let method = if signing.provisioning_profile.is_some()
            || matches!(signing.mode, ResolvedAppleMode::Certificate { .. })
        {
            "app-store-connect"
        } else {
            "development"
        };
        return Ok(IosCompanionPackageMode::SignedIpa { team_id, export_method: method });
    }
    Ok(IosCompanionPackageMode::SimulatorZipFallback {
        reason: "no Apple Team ID / distribution signing configured; falling back to ios-sim .app.zip"
            .to_owned(),
    })
}

/// Output `.dmg` path for macOS Companion builds.
pub(crate) fn macos_dmg_path(out_dir: &Path, executable: &str, version: &str, unsigned: bool) -> PathBuf {
    let suffix = if unsigned { "-unsigned" } else { "" };
    out_dir.join(format!("{executable}-v{version}-universal{suffix}.dmg"))
}

/// Output `.ipa` path for signed iOS Companion builds.
pub(crate) fn ios_ipa_path(out_dir: &Path, executable: &str, version: &str) -> PathBuf {
    out_dir.join(format!("{executable}-v{version}.ipa"))
}

/// Output `.app.zip` path for `ios-sim` Companion builds (or iOS unsigned fallback).
pub(crate) fn ios_sim_zip_path(out_dir: &Path, executable: &str, version: &str) -> PathBuf {
    out_dir.join(format!("{executable}-v{version}-ios-sim.app.zip"))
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

/// Builds the `hdiutil create` command for packaging a macOS `.dmg` from a staged directory.
pub(crate) fn build_macos_dmg_command(
    stage_dir: &Path,
    volume_name: &str,
    dmg_path: &Path,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("hdiutil");
    cmd.args([
        "create",
        "-volname",
        volume_name,
        "-srcfolder",
        &stage_dir.display().to_string(),
        "-ov",
        "-format",
        "UDZO",
        &dmg_path.display().to_string(),
    ]);
    cmd
}

/// Renders an Xcode `ExportOptions.plist` for `xcodebuild -exportArchive`.
pub(crate) fn render_ios_export_options_plist(
    team_id: &str,
    bundle_id: &str,
    method: &str,
    provisioning_profile_name: Option<&str>,
) -> String {
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n\
         \x20 <key>method</key>\n\
         \x20 <string>{}</string>\n\
         \x20 <key>teamID</key>\n\
         \x20 <string>{}</string>\n\
         \x20 <key>signingStyle</key>\n\
         \x20 <string>{}</string>\n\
         \x20 <key>stripSwiftSymbols</key>\n\
         \x20 <true/>\n",
        xml_escape(method),
        xml_escape(team_id),
        if provisioning_profile_name.is_some() { "manual" } else { "automatic" },
    );
    if let Some(profile) = provisioning_profile_name {
        out.push_str(&format!(
            "  <key>provisioningProfiles</key>\n\
             \x20 <dict>\n\
             \x20   <key>{}</key>\n\
             \x20   <string>{}</string>\n\
             \x20 </dict>\n",
            xml_escape(bundle_id),
            xml_escape(profile),
        ));
    }
    out.push_str("</dict>\n</plist>\n");
    out
}

/// Builds the `xcodebuild archive` command for a signed iOS Companion build.
pub(crate) fn build_ios_archive_command(
    xcodeproj: &Path,
    scheme: &str,
    archive_path: &Path,
    team_id: &str,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("xcodebuild");
    cmd.args([
        "-project",
        &xcodeproj.display().to_string(),
        "-scheme",
        scheme,
        "-configuration",
        "Release",
        "-sdk",
        "iphoneos",
        "-destination",
        "generic/platform=iOS",
        "-archivePath",
        &archive_path.display().to_string(),
        "-allowProvisioningUpdates",
        &format!("DEVELOPMENT_TEAM={team_id}"),
        "NV_SKIP_CARGO_PHASE=1",
        "archive",
    ]);
    cmd
}

/// Builds the `xcodebuild -exportArchive` command emitting an `.ipa`.
pub(crate) fn build_ios_export_archive_command(
    archive_path: &Path,
    export_options_plist: &Path,
    export_dir: &Path,
) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("xcodebuild");
    cmd.args([
        "-exportArchive",
        "-archivePath",
        &archive_path.display().to_string(),
        "-exportOptionsPlist",
        &export_options_plist.display().to_string(),
        "-exportPath",
        &export_dir.display().to_string(),
        "-allowProvisioningUpdates",
    ]);
    cmd
}

/// Builds the `ditto` command archiving an `ios-sim` `.app` bundle into `.app.zip`.
pub(crate) fn build_ios_sim_zip_command(app_bundle: &Path, zip_path: &Path) -> ResolvedCommand {
    let mut cmd = ResolvedCommand::new("ditto");
    cmd.args([
        "-c",
        "-k",
        "--sequesterRsrc",
        "--keepParent",
        &app_bundle.display().to_string(),
        &zip_path.display().to_string(),
    ]);
    cmd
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
    let apprun = format!(
        "#!/bin/sh\nset -eu\nHERE=\"$(dirname \"$(readlink -f \"$0\")\")\"\nexec \"$HERE/usr/bin/{executable}\" \"$@\"\n"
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

    let icon_png_bytes = resolve_linux_icon_png(manifest_dir, manifest)?;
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

fn resolve_linux_icon_png(manifest_dir: &Path, manifest: &NvManifest) -> Result<Vec<u8>, String> {
    let icon_rel = manifest
        .app
        .icon
        .as_deref()
        .or_else(|| manifest.app.splash.as_ref().and_then(|s| s.image.as_deref()));
    if let Some(rel) = icon_rel {
        let src = manifest_dir.join(rel);
        if src.is_file() {
            let bytes = fs::read(&src)
                .map_err(|e| format!("failed to read icon '{}': {e}", src.display()))?;
            let fmt = SplashImageFormat::from_path(&src)?;
            return Ok(rasterize_splash_image(&bytes, fmt, 256, 1.0)?.bytes);
        }
    }
    let solid_rgba = [0x0B, 0x0F, 0x19, 0xFF].repeat(64 * 64);
    nativeview_image::cache::encode_rgba_png(64, 64, &solid_rgba)
        .map_err(|e| format!("failed to encode fallback icon PNG: {e}"))
}
