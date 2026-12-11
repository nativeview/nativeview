//! Redacted, deterministic `--dry-run` signing plan formatting for `nv build`, `nv run`,
//! and export packages (`rn-pkg`, `nitro-ui-pkg`).

use std::path::Path;

use nativeview_cli::manifest::{AndroidArtifactFormat, NvManifest};

use super::android::{
    build_android_aab_sign_commands, build_android_apk_sign_commands, resolve_android_signing,
    ResolvedAndroidSigning,
};
use super::apple::{
    build_apple_codesign_commands, build_apple_notarize_commands,
    embedded_provisioning_profile_dest, resolve_apple_signing, ApplePlatform, ResolvedAppleMode,
    ResolvedAppleSigning,
};
use super::apple_staged::{build_apple_staged_codesign_commands, resolve_apple_tui_signing};
use super::linux::{build_linux_sign_commands, resolve_linux_signing, ResolvedLinuxSigning};
use super::windows::{
    build_windows_sign_commands, planned_windows_tool, resolve_windows_signing,
    ResolvedWindowsSigning,
};
use super::{EnvLookup, SigningCliArgs};

/// Appends the redacted Apple `.app` signing (+ optional notarization) lines into a dry-run plan.
pub(crate) fn append_apple_signing_plan(
    out: &mut String,
    config: &ResolvedAppleSigning,
    app_bundle: &Path,
    bundle_id: &str,
    nested_dylib: Option<&Path>,
    has_entitlements: bool,
) {
    out.push_str(&format!("  signing   {}\n", config.mode_summary()));
    if let Some(ref profile) = config.provisioning_profile {
        let dest = embedded_provisioning_profile_dest(app_bundle, config.platform);
        out.push_str(&format!("  profile   {} -> {}\n", profile.display(), dest.display()));
    }
    let ent_path = config
        .entitlements_file
        .clone()
        .or_else(|| has_entitlements.then(|| app_bundle.with_extension("entitlements")));
    let nested = nested_dylib.map(|p| vec![p.to_path_buf()]).unwrap_or_default();
    for cmd in build_apple_codesign_commands(config, app_bundle, bundle_id, &nested, ent_path.as_deref()) {
        out.push_str(&format!("  cmd       {}\n", cmd.format_redacted()));
    }
    if let Some(ref notarize) = config.notarize {
        let zip = app_bundle.with_extension("notarize.zip");
        for cmd in build_apple_notarize_commands(notarize, app_bundle, &zip) {
            out.push_str(&format!("  cmd       {}\n", cmd.format_redacted()));
        }
    }
}

/// Appends redacted Apple `codesign` plan lines for standalone staged macOS `--shell tui`
/// binaries (and fails closed if `.app`-only signing flags like `--notarize` are passed).
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_apple_staged_signing_plan(
    out: &mut String,
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    cli_team: Option<&str>,
    artifacts: &[&Path],
    release: bool,
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    let resolved = resolve_apple_tui_signing(manifest, cli, cli_team, release, base_dir, env)?;
    out.push_str(&format!("  sign  {}\n", resolved.mode_summary()));
    for cmd in build_apple_staged_codesign_commands(&resolved, artifacts) {
        out.push_str(&format!("  cmd   {}\n", cmd.format_redacted()));
    }
    Ok(())
}

/// Appends the redacted Apple XCFramework signing lines into an export package dry-run plan.
pub(crate) fn append_xcframework_signing_plan(
    out: &mut String,
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    xcframework_path: &Path,
    release: bool,
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    let config =
        resolve_apple_signing(manifest, cli, None, ApplePlatform::Xcframework, release, base_dir, env)?;
    if let ResolvedAppleMode::Certificate { ref identity, timestamp, ref keychain, .. } = config.mode
    {
        let mut line = format!("  cmd  codesign --force --sign {identity}");
        if timestamp {
            line.push_str(" --timestamp");
        }
        if let Some(kc) = keychain {
            line.push_str(&format!(" --keychain {}", kc.display()));
        }
        line.push_str(&format!(" {}\n", xcframework_path.display()));
        out.push_str(&line);
    }
    Ok(())
}

/// Appends redacted Android signing plan lines (debug keystore or release `apksigner`/`jarsigner`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_android_signing_plan(
    out: &mut String,
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    debug_keystore: &Path,
    apk_path: &Path,
    release: bool,
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    let resolved = resolve_android_signing(
        manifest,
        cli,
        debug_keystore.to_path_buf(),
        release,
        base_dir,
        env,
    )?;
    out.push_str(&format!("  sign  {}\n", resolved.mode_summary()));
    match &resolved {
        ResolvedAndroidSigning::Debug { .. } | ResolvedAndroidSigning::Disabled => {}
        ResolvedAndroidSigning::Release(rel) => match rel.format {
            AndroidArtifactFormat::Apk => {
                let cmds = build_android_apk_sign_commands(
                    &resolved,
                    Path::new("zipalign"),
                    Path::new("apksigner"),
                    Path::new("<unsigned.apk>"),
                    Path::new("<aligned.apk>"),
                    apk_path,
                );
                for cmd in cmds {
                    out.push_str(&format!("  cmd   {}\n", cmd.format_redacted()));
                }
            }
            AndroidArtifactFormat::Aab => {
                let aab = apk_path.with_extension("aab");
                for cmd in build_android_aab_sign_commands(rel, Path::new("jarsigner"), &aab) {
                    out.push_str(&format!("  cmd   {}\n", cmd.format_redacted()));
                }
            }
        },
    }
    Ok(())
}

/// Appends redacted Windows Authenticode signing plan lines for staged binaries.
pub(crate) fn append_windows_signing_plan(
    out: &mut String,
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    artifacts: &[&Path],
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    let resolved = resolve_windows_signing(manifest, cli, base_dir, env)?;
    out.push_str(&format!("  sign  {}\n", resolved.mode_summary()));
    if let ResolvedWindowsSigning::Authenticode(ref cfg) = resolved {
        let tool = planned_windows_tool(cfg);
        for artifact in artifacts {
            let staged = artifact.with_extension("signed-tmp");
            let cmds = build_windows_sign_commands(cfg, tool, artifact, &staged, None)?;
            for cmd in cmds {
                out.push_str(&format!("  cmd   {}\n", cmd.format_redacted()));
            }
        }
    }
    Ok(())
}

/// Appends redacted Linux GPG / hook signing plan lines for staged binaries.
pub(crate) fn append_linux_signing_plan(
    out: &mut String,
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    artifacts: &[&Path],
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<(), String> {
    let resolved = resolve_linux_signing(manifest, cli, base_dir, env)?;
    out.push_str(&format!("  sign  {}\n", resolved.mode_summary()));
    if !matches!(resolved, ResolvedLinuxSigning::Disabled) {
        for artifact in artifacts {
            let (cmds, _) = build_linux_sign_commands(&resolved, artifact);
            for cmd in cmds {
                out.push_str(&format!("  cmd   {}\n", cmd.format_redacted()));
            }
        }
    }
    Ok(())
}
