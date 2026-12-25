//! Companion-specific signing-fallback resolver and output-path helpers for `nv build --companion`.
//!
//! All platform packaging primitives live in `crate::build::package::{macos, ios, windows, linux, android}`.

use std::path::{Path, PathBuf};

use nativeview_cli::manifest::NvManifest;

use crate::build::apple::ios_device::IosExportMethod;
use crate::build::package::ios::{
    resolve_ios_asc_auth_key, resolve_provisioning_profile_specifier, IosArchiveSigningOptions,
};
use crate::build::signing::apple::{resolve_apple_signing, ApplePlatform, ResolvedAppleMode};
use crate::build::signing::EnvLookup;
use crate::build::target::ResolvedBuildPlan;

#[cfg(test)]
pub(crate) use crate::build::package::linux::stage_linux_appdir;
pub(crate) use crate::build::package::linux::{build_appimagetool_command, linux_appimage_path};
pub(crate) use crate::build::package::windows::{
    build_makeappx_command, windows_msix_path, windows_portable_zip_path,
};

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
