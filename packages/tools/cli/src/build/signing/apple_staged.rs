//! Apple `codesign` resolution and execution for standalone staged macOS Mach-O binaries
//! (`nv build --target macos --shell tui`), rejecting `.app`-bundle-only options (`--notarize`,
//! `--provisioning-profile`) rather than silently ignoring them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::NvManifest;

use super::apple::{
    push_common_codesign_flags, resolve_apple_signing, ApplePlatform, ResolvedAppleMode,
    ResolvedAppleSigning,
};
use super::{
    env_flag_enabled, resolve_first_env, run_resolved_command, EnvLookup, ResolvedCommand,
    SigningCliArgs, SigningOutcome,
};

/// Validates Apple signing configuration for standalone macOS `--shell tui` staged binaries.
/// `.app`-bundle-only options (`--provisioning-profile`, `--notarize`) are explicitly rejected
/// before credential/mode resolution rather than silently ignored or masked by notary credential
/// errors.
pub(crate) fn resolve_apple_tui_signing(
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    cli_team: Option<&str>,
    release: bool,
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<ResolvedAppleSigning, String> {
    let has_provisioning_profile = cli.provisioning_profile.is_some()
        || resolve_first_env(
            env,
            &["NV_SIGN_APPLE_PROVISIONING_PROFILE", "NV_SIGN_APPLE_PROFILE"],
        )
        .is_some()
        || manifest.signing.apple.provisioning_profile.is_some();
    if has_provisioning_profile {
        return Err(
            "Apple provisioning profiles require a macOS `.app` bundle and cannot be used with `--shell tui`"
                .to_owned(),
        );
    }
    let wants_notarize = cli.notarize
        || env_flag_enabled(env, "NV_SIGN_APPLE_NOTARIZE")
        || manifest.signing.apple.notarize.as_ref().is_some_and(|c| c.enabled);
    if wants_notarize {
        return Err(
            "Apple notarization (`--notarize` / `[signing.apple.notarize]`) requires a macOS `.app` bundle and is not supported with `--shell tui`"
                .to_owned(),
        );
    }
    resolve_apple_signing(
        manifest,
        cli,
        cli_team,
        ApplePlatform::Macos,
        release,
        base_dir,
        env,
    )
}

/// Builds ordered `codesign` + `--verify --strict` commands for standalone staged macOS Mach-O
/// binaries (`--shell tui`).
pub(crate) fn build_apple_staged_codesign_commands(
    config: &ResolvedAppleSigning,
    artifacts: &[&Path],
) -> Vec<ResolvedCommand> {
    if config.mode == ResolvedAppleMode::Disabled {
        return Vec::new();
    }
    let mut cmds = Vec::with_capacity(artifacts.len() * 2);
    for (idx, artifact) in artifacts.iter().enumerate() {
        let mut sign = ResolvedCommand::new("codesign");
        push_common_codesign_flags(&mut sign, &config.mode);
        if idx == 0
            && let Some(ref ent) = config.entitlements_file
        {
            sign.args(["--entitlements", &ent.display().to_string()]);
        }
        sign.arg(artifact.display().to_string());
        cmds.push(sign);

        let mut verify = ResolvedCommand::new("codesign");
        verify.args(["--verify", "--strict", &artifact.display().to_string()]);
        cmds.push(verify);
    }
    cmds
}

/// Signs standalone staged macOS Mach-O binaries (`--shell tui`) with `codesign`.
pub(crate) fn sign_apple_staged_binaries(
    config: &ResolvedAppleSigning,
    artifacts: &[PathBuf],
) -> Result<SigningOutcome, String> {
    if config.mode == ResolvedAppleMode::Disabled {
        return Ok(SigningOutcome {
            mode_label: config.mode_summary(),
            detached_signatures: Vec::new(),
            notes: vec!["Apple signing disabled via configuration".to_owned()],
        });
    }
    if let Some(ref ent_file) = config.entitlements_file {
        if !ent_file.is_file() {
            return Err(format!("Apple entitlements file not found at '{}'", ent_file.display()));
        }
        let mut lint = ResolvedCommand::new("plutil");
        lint.args(["-lint", &ent_file.display().to_string()]);
        run_resolved_command(&lint, &BTreeMap::new())?;
    }
    let refs: Vec<&Path> = artifacts.iter().map(PathBuf::as_path).collect();
    let cmds = build_apple_staged_codesign_commands(config, &refs);
    let empty_env = BTreeMap::new();
    for cmd in &cmds {
        run_resolved_command(cmd, &empty_env)?;
    }
    Ok(SigningOutcome {
        mode_label: config.mode_summary(),
        detached_signatures: Vec::new(),
        notes: vec![format!(
            "signed {} staged Mach-O binary(ies) ({})",
            artifacts.len(),
            config.mode_summary()
        )],
    })
}
