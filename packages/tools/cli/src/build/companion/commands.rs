//! Pure output-path helpers, packaging command builders, iOS ExportOptions.plist rendering,
//! signing-fallback resolvers, and Linux AppDir staging for `nv build --companion`.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{ManifestAppInfo, NvManifest, WindowsArch};
use nativeview_codegen::xml_escape;

use crate::build::apple::macos_bundle::set_mode;
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform, ResolvedAppleMode};
use crate::build::signing::{resolve_first_env, EnvLookup, ResolvedCommand};
use crate::build::splash_assets::{rasterize_splash_image, SplashImageFormat};
use crate::build::target::ResolvedBuildPlan;
use crate::build::web_bundle::copy_file_ensuring_parent;

/// Optional App Store Connect API key credentials for `xcodebuild -allowProvisioningUpdates`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosXcodeAuthKey {
    pub key_path: PathBuf,
    pub key_id: String,
    pub issuer_id: String,
}

/// Resolved signing inputs for `xcodebuild archive` and `-exportArchive`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IosArchiveSigningOptions {
    pub team_id: String,
    pub export_method: &'static str,
    /// Provisioning profile specifier (UUID or Name) for Manual signing when a
    /// `.mobileprovision` profile is supplied (`NV_SIGN_APPLE_PROVISIONING_PROFILE`).
    pub provisioning_profile_specifier: Option<String>,
    /// Optional code-signing identity (e.g. `"Apple Distribution: ..."`) for Manual signing.
    pub code_sign_identity: Option<String>,
    /// Optional App Store Connect API key for Automatic signing in headless CI.
    pub asc_auth_key: Option<IosXcodeAuthKey>,
}

/// Selected iOS Companion packaging mode based on signing availability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum IosCompanionPackageMode {
    /// Full signed `xcodebuild archive` + `-exportArchive` `.ipa`.
    SignedIpa(IosArchiveSigningOptions),
    /// Graceful fallback when Apple distribution signing secrets are unset.
    SimulatorZipFallback { reason: String },
}

/// Extracts a top-level `<key>K</key><string>V</string>` value from an Apple XML plist slice.
fn plist_string_value(xml: &str, key: &str) -> Option<String> {
    let key_tag = format!("<key>{key}</key>");
    let after_key = xml.split_once(&key_tag)?.1;
    let trimmed = after_key.trim_start();
    let after_open = trimmed.strip_prefix("<string>")?;
    let val = after_open.split_once("</string>")?.0.trim();
    if val.is_empty() {
        return None;
    }
    Some(
        val.replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'"),
    )
}

/// Extracts the provisioning profile `UUID` (or `Name` fallback) from the embedded XML plist
/// inside a CMS-signed `.mobileprovision` file without shelling out to `security`.
pub(crate) fn parse_mobileprovision_specifier(bytes: &[u8]) -> Option<String> {
    let start = bytes.windows(6).position(|w| w == b"<plist")?;
    let end_tag = b"</plist>";
    let rel_end = bytes[start..].windows(end_tag.len()).position(|w| w == end_tag)?;
    let xml = std::str::from_utf8(&bytes[start..start + rel_end + end_tag.len()]).ok()?;
    plist_string_value(xml, "UUID").or_else(|| plist_string_value(xml, "Name"))
}

fn resolve_provisioning_profile_specifier(
    profile_path: Option<&Path>,
    env: &dyn EnvLookup,
) -> Option<String> {
    if let Some((_, explicit)) =
        resolve_first_env(env, &["NV_SIGN_APPLE_PROVISIONING_PROFILE_SPECIFIER"])
    {
        return Some(explicit);
    }
    let path = profile_path?;
    if let Ok(bytes) = fs::read(path)
        && let Some(spec) = parse_mobileprovision_specifier(&bytes)
    {
        return Some(spec);
    }
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext.eq_ignore_ascii_case("mobileprovision") || ext.eq_ignore_ascii_case("provisionprofile") {
        path.file_stem().and_then(|s| s.to_str()).filter(|s| !s.is_empty()).map(str::to_owned)
    } else {
        Some(path.display().to_string())
    }
}

fn resolve_ios_asc_auth_key(env: &dyn EnvLookup) -> Option<IosXcodeAuthKey> {
    let (_, key_path) =
        resolve_first_env(env, &["APPLE_ASC_API_KEY_PATH", "NV_SIGN_APPLE_API_KEY_PATH"])?;
    let (_, key_id) =
        resolve_first_env(env, &["APPLE_ASC_API_KEY_ID", "NV_SIGN_APPLE_API_KEY_ID"])?;
    let (_, issuer_id) =
        resolve_first_env(env, &["APPLE_ASC_API_ISSUER", "NV_SIGN_APPLE_API_ISSUER"])?;
    Some(IosXcodeAuthKey { key_path: PathBuf::from(key_path), key_id, issuer_id })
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
            "app-store-connect"
        } else {
            "development"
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

/// Returns `true` when `path` begins with a Mach-O universal ("fat") binary header magic.
pub(crate) fn is_macho_universal_binary(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if file.read_exact(&mut magic).is_err() {
        return false;
    }
    matches!(
        magic,
        [0xCA, 0xFE, 0xBA, 0xBE]
            | [0xBE, 0xBA, 0xFE, 0xCA]
            | [0xCA, 0xFE, 0xBA, 0xBF]
            | [0xBF, 0xBA, 0xFE, 0xCA]
    )
}

/// Resolves the macOS `.dmg` architecture label: `"universal"` when a universal
/// `NV_COMPANION_PREBUILT_SHELL_BIN` is supplied, otherwise the current host `env::consts::ARCH`.
pub(crate) fn macos_dmg_arch_label(prebuilt_shell_bin: Option<&Path>) -> &'static str {
    if let Some(path) = prebuilt_shell_bin
        && (!path.exists() || is_macho_universal_binary(path))
    {
        return "universal";
    }
    std::env::consts::ARCH
}

/// Output `.dmg` path for macOS Companion builds.
pub(crate) fn macos_dmg_path(
    out_dir: &Path,
    executable: &str,
    version: &str,
    arch_label: &str,
    unsigned: bool,
) -> PathBuf {
    let suffix = if unsigned { "-unsigned" } else { "" };
    out_dir.join(format!("{executable}-v{version}-{arch_label}{suffix}.dmg"))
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
    signing: &IosArchiveSigningOptions,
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
    ]);
    if let Some(ref profile) = signing.provisioning_profile_specifier {
        let identity = signing.code_sign_identity.as_deref().unwrap_or("Apple Distribution");
        cmd.args([
            "CODE_SIGN_STYLE=Manual",
            &format!("PROVISIONING_PROFILE_SPECIFIER={profile}"),
            &format!("CODE_SIGN_IDENTITY={identity}"),
        ]);
    } else {
        cmd.arg("-allowProvisioningUpdates");
        if let Some(ref auth) = signing.asc_auth_key {
            cmd.args([
                "-authenticationKeyPath",
                &auth.key_path.display().to_string(),
                "-authenticationKeyID",
                &auth.key_id,
                "-authenticationKeyIssuerID",
                &auth.issuer_id,
            ]);
        }
    }
    cmd.args([
        &format!("DEVELOPMENT_TEAM={}", signing.team_id),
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
    signing: &IosArchiveSigningOptions,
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
    ]);
    if signing.provisioning_profile_specifier.is_none() {
        cmd.arg("-allowProvisioningUpdates");
        if let Some(ref auth) = signing.asc_auth_key {
            cmd.args([
                "-authenticationKeyPath",
                &auth.key_path.display().to_string(),
                "-authenticationKeyID",
                &auth.key_id,
                "-authenticationKeyIssuerID",
                &auth.issuer_id,
            ]);
        }
    }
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
