//! Linux artifact signing via GPG detached signatures (`gpg --batch --yes --detach-sign`) or a
//! custom package signing hook executable.
//!
//! GPG passphrases are fed strictly over `--passphrase-fd 0` stdin (never argv or logs).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{LinuxSignTool, NvManifest, SigningModeConfig};

use super::{
    find_tool_on_path, resolve_first_env, resolve_path_from, resolve_secret_env,
    resolve_signing_mode, run_resolved_command, EnvLookup, ResolvedCommand, SecretValue,
    SigningCliArgs, SigningOutcome,
};

/// Resolved Linux GPG signing configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LinuxGpgConfig {
    pub key_id: Option<String>,
    pub passphrase: Option<SecretValue>,
    pub homedir: Option<PathBuf>,
    pub armor: bool,
    pub digest_algorithm: String,
}

/// Complete resolved Linux signing state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedLinuxSigning {
    Disabled,
    Gpg(LinuxGpgConfig),
    Hook { command: String },
}

impl ResolvedLinuxSigning {
    pub(crate) fn mode_summary(&self) -> String {
        match self {
            Self::Disabled => "disabled (unsigned)".to_owned(),
            Self::Gpg(cfg) => {
                let key = cfg.key_id.as_deref().unwrap_or("<default-gpg-key>");
                let ext = if cfg.armor { ".asc" } else { ".sig" };
                format!("gpg detached ({key}, {ext}, digest={})", cfg.digest_algorithm)
            }
            Self::Hook { command } => format!("package hook ({command})"),
        }
    }
}

/// Detached signature output path for `artifact` (`<artifact>.asc` when armored, else `<artifact>.sig`).
pub(crate) fn detached_signature_path(artifact: &Path, armor: bool) -> PathBuf {
    let mut name = artifact.as_os_str().to_os_string();
    name.push(if armor { ".asc" } else { ".sig" });
    PathBuf::from(name)
}

/// Resolves Linux signing configuration from CLI flags, env vars, and `nativeview.toml`.
pub(crate) fn resolve_linux_signing(
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<ResolvedLinuxSigning, String> {
    let mode_cfg = resolve_signing_mode(manifest, cli, env)?;
    match mode_cfg {
        SigningModeConfig::Disabled | SigningModeConfig::Adhoc => {
            return Ok(ResolvedLinuxSigning::Disabled);
        }
        SigningModeConfig::Auto | SigningModeConfig::Release => {}
    }

    let cfg = &manifest.signing.linux;
    let hook_cmd = resolve_first_env(env, &["NV_SIGN_LINUX_SIGN_HOOK"])
        .map(|(_, v)| v)
        .or_else(|| cfg.hook_command.clone());

    if cfg.tool == LinuxSignTool::Hook {
        if let Some(command) = hook_cmd {
            return Ok(ResolvedLinuxSigning::Hook { command });
        }
        if mode_cfg == SigningModeConfig::Release {
            return Err(
                "Linux hook signing is enabled (`[signing.linux] tool = \"hook\"`) but no hook command is configured; set `NV_SIGN_LINUX_SIGN_HOOK` or `[signing.linux].hook_command`"
                    .to_owned(),
            );
        }
        return Ok(ResolvedLinuxSigning::Disabled);
    }

    let key_env = cfg.gpg_key_id_env.as_deref().unwrap_or("NV_SIGN_LINUX_GPG_KEY");
    let pass_env = cfg.passphrase_env.as_deref().unwrap_or("NV_SIGN_LINUX_GPG_PASSPHRASE");

    let key_id = cli
        .gpg_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| resolve_first_env(env, &[key_env, "GPG_KEY_ID"]).map(|(_, v)| v))
        .or_else(|| cfg.gpg_key_id.clone());

    let passphrase = resolve_secret_env(env, &[pass_env]);
    let homedir = resolve_first_env(env, &["NV_SIGN_LINUX_GPG_HOMEDIR", "GNUPGHOME"])
        .map(|(_, v)| PathBuf::from(v))
        .or_else(|| cfg.gpg_homedir.as_deref().map(PathBuf::from))
        .map(|p| resolve_path_from(&p, base_dir));

    if key_id.is_none() && passphrase.is_none() {
        if mode_cfg == SigningModeConfig::Release {
            return Err(format!(
                "Linux GPG signing is required (`mode = \"release\"`) but no GPG key ID is configured; pass `--gpg-key <KEY_ID>`, set `{key_env}` (or `GPG_KEY_ID`), or configure `[signing.linux].gpg_key_id`"
            ));
        }
        return Ok(ResolvedLinuxSigning::Disabled);
    }

    Ok(ResolvedLinuxSigning::Gpg(LinuxGpgConfig {
        key_id,
        passphrase,
        homedir,
        armor: cfg.armor,
        digest_algorithm: cfg.digest_algorithm.clone(),
    }))
}

/// Builds exact GPG detached-sign + verify commands (or custom hook command) for `artifact`.
pub(crate) fn build_linux_sign_commands(
    config: &ResolvedLinuxSigning,
    artifact: &Path,
) -> (Vec<ResolvedCommand>, Option<PathBuf>) {
    match config {
        ResolvedLinuxSigning::Disabled => (Vec::new(), None),
        ResolvedLinuxSigning::Gpg(cfg) => {
            let sig_path = detached_signature_path(artifact, cfg.armor);
            let mut sign = ResolvedCommand::new("gpg");
            sign.args(["--batch", "--yes", "--detach-sign"]);
            if cfg.armor {
                sign.arg("--armor");
            }
            sign.args(["--digest-algo", &cfg.digest_algorithm]);
            if let Some(home) = &cfg.homedir {
                sign.args(["--homedir", &home.display().to_string()]);
            }
            if let Some(key) = &cfg.key_id {
                sign.args(["--local-user", key]);
            }
            if let Some(pass) = &cfg.passphrase {
                sign.args(["--pinentry-mode", "loopback", "--passphrase-fd", "0"]);
                sign.stdin_secret(pass.clone());
            }
            sign.args([
                "--output",
                &sig_path.display().to_string(),
                &artifact.display().to_string(),
            ]);

            let mut verify = ResolvedCommand::new("gpg");
            verify.arg("--batch");
            if let Some(home) = &cfg.homedir {
                verify.args(["--homedir", &home.display().to_string()]);
            }
            verify.args([
                "--verify",
                &sig_path.display().to_string(),
                &artifact.display().to_string(),
            ]);

            (vec![sign, verify], Some(sig_path))
        }
        ResolvedLinuxSigning::Hook { command } => {
            let mut cmd = ResolvedCommand::new(command.clone());
            cmd.arg(artifact.display().to_string());
            (vec![cmd], None)
        }
    }
}

/// Executes Linux signing (GPG detached signatures or package hook) over `artifacts`.
pub(crate) fn sign_linux_artifacts(
    config: &ResolvedLinuxSigning,
    artifacts: &[PathBuf],
) -> Result<SigningOutcome, String> {
    match config {
        ResolvedLinuxSigning::Disabled => Ok(SigningOutcome {
            mode_label: config.mode_summary(),
            ..Default::default()
        }),
        ResolvedLinuxSigning::Gpg(_) => {
            if find_tool_on_path("gpg").is_none() {
                return Err(
                    "Linux GPG signing requires `gpg` on PATH (install GnuPG or configure `[signing.linux] tool = \"hook\"`)"
                        .to_owned(),
                );
            }
            let empty_env = BTreeMap::new();
            let mut sigs = Vec::new();
            let mut notes = Vec::new();
            for artifact in artifacts {
                if !artifact.is_file() {
                    return Err(format!("Linux artifact to sign not found: '{}'", artifact.display()));
                }
                let (cmds, sig_path) = build_linux_sign_commands(config, artifact);
                for cmd in &cmds {
                    run_resolved_command(cmd, &empty_env)?;
                }
                if let Some(sig) = sig_path {
                    notes.push(format!("sig: {}", sig.display()));
                    sigs.push(sig);
                }
            }
            Ok(SigningOutcome {
                mode_label: config.mode_summary(),
                detached_signatures: sigs,
                notes,
            })
        }
        ResolvedLinuxSigning::Hook { command } => {
            if find_tool_on_path(command).is_none() {
                return Err(format!(
                    "Linux signing hook executable '{command}' was not found on PATH or as a file"
                ));
            }
            let mut notes = Vec::new();
            for artifact in artifacts {
                if !artifact.is_file() {
                    return Err(format!("Linux artifact to sign not found: '{}'", artifact.display()));
                }
                let mut hook_env = BTreeMap::new();
                hook_env.insert("NV_SIGN_ARTIFACT".to_owned(), artifact.display().to_string());
                if let Some(parent) = artifact.parent() {
                    hook_env.insert("NV_SIGN_ARTIFACT_DIR".to_owned(), parent.display().to_string());
                }
                let (cmds, _) = build_linux_sign_commands(config, artifact);
                for cmd in &cmds {
                    run_resolved_command(cmd, &hook_env)?;
                }
                notes.push(format!("hook ({command}): {}", artifact.display()));
            }
            Ok(SigningOutcome {
                mode_label: config.mode_summary(),
                detached_signatures: Vec::new(),
                notes,
            })
        }
    }
}
