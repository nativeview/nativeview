//! Windows Authenticode signing via `signtool`, `osslsigncode`, or `rcodesign`.
//!
//! Supports `.pfx`/`.p12` files (with env-resolved password) or Windows Certificate Store thumbprints
//! (`signtool /sha1`), plus optional RFC-3161 timestamping (URL resolved from CLI/env/manifest,
//! zero hardcoded endpoints).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{NvManifest, SigningModeConfig, WindowsSignTool};

use super::{
    find_tool_on_path, resolve_first_env, resolve_path_from, resolve_secret_env,
    resolve_signing_mode, run_resolved_command, EnvLookup, ResolvedCommand, SecretValue,
    SigningCliArgs, SigningOutcome, TempSecretFile,
};

/// Concrete Windows Authenticode tool selected for command generation / execution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolvedWindowsTool {
    Signtool,
    Osslsigncode,
    Rcodesign,
}

impl ResolvedWindowsTool {
    pub(crate) const fn bin_name(self) -> &'static str {
        match self {
            Self::Signtool => "signtool",
            Self::Osslsigncode => "osslsigncode",
            Self::Rcodesign => "rcodesign",
        }
    }
}

/// Certificate input for Windows Authenticode signing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WindowsCertSource {
    Pfx { path: PathBuf, password: Option<SecretValue> },
    Thumbprint { sha1: String },
}

/// Resolved Windows signing configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WindowsAuthenticodeConfig {
    pub requested_tool: WindowsSignTool,
    pub cert: WindowsCertSource,
    pub timestamp_url: Option<String>,
    pub digest_algorithm: String,
    pub description: Option<String>,
    pub description_url: Option<String>,
}

/// Complete resolved Windows signing state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedWindowsSigning {
    Disabled,
    Authenticode(WindowsAuthenticodeConfig),
}

impl ResolvedWindowsSigning {
    pub(crate) fn mode_summary(&self) -> String {
        match self {
            Self::Disabled => "disabled (unsigned)".to_owned(),
            Self::Authenticode(cfg) => {
                let cert_desc = match &cfg.cert {
                    WindowsCertSource::Pfx { path, .. } => format!("pfx={}", path.display()),
                    WindowsCertSource::Thumbprint { sha1 } => format!("thumbprint={sha1}"),
                };
                let ts = cfg
                    .timestamp_url
                    .as_deref()
                    .map(|u| format!(", tsa={u}"))
                    .unwrap_or_default();
                format!("authenticode ({}, {cert_desc}, digest={}{ts})", cfg.requested_tool.as_str(), cfg.digest_algorithm)
            }
        }
    }
}

fn validate_url_arg(raw: &str, source: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
        || trimmed.chars().any(char::is_whitespace)
    {
        return Err(format!(
            "invalid Windows timestamp URL '{trimmed}' from {source} (expected http:// or https:// without whitespace)"
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_thumbprint_arg(raw: &str, source: &str) -> Result<String, String> {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != ':')
        .collect();
    if (cleaned.len() != 40 && cleaned.len() != 64)
        || !cleaned.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(format!(
            "invalid Windows certificate thumbprint '{raw}' from {source} (expected 40-char SHA-1 or 64-char SHA-256 hex)"
        ));
    }
    Ok(cleaned.to_ascii_uppercase())
}

/// Resolves Windows Authenticode signing configuration from CLI, env vars, and `nativeview.toml`.
pub(crate) fn resolve_windows_signing(
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<ResolvedWindowsSigning, String> {
    let mode_cfg = resolve_signing_mode(manifest, cli, env)?;
    match mode_cfg {
        SigningModeConfig::Disabled | SigningModeConfig::Adhoc => {
            return Ok(ResolvedWindowsSigning::Disabled);
        }
        SigningModeConfig::Auto | SigningModeConfig::Release => {}
    }

    let cfg = &manifest.signing.windows;
    let pfx_env = cfg.pfx_path_env.as_deref().unwrap_or("NV_SIGN_WINDOWS_PFX");
    let pass_env = cfg.pfx_password_env.as_deref().unwrap_or("NV_SIGN_WINDOWS_PFX_PASS");

    let pfx_path = cli
        .pfx
        .clone()
        .or_else(|| resolve_first_env(env, &[pfx_env, "WINDOWS_PFX_PATH"]).map(|(_, v)| PathBuf::from(v)))
        .or_else(|| cfg.pfx_path.as_deref().map(PathBuf::from))
        .map(|p| resolve_path_from(&p, base_dir));

    let pfx_password = resolve_secret_env(env, &[pass_env, "WINDOWS_PFX_PASSWORD"]);

    let thumbprint = if let Some(raw) = cli.cert_thumbprint.as_deref() {
        Some(validate_thumbprint_arg(raw, "--cert-thumbprint")?)
    } else if let Some((_, raw)) = resolve_first_env(env, &["NV_SIGN_WINDOWS_THUMBPRINT"]) {
        Some(validate_thumbprint_arg(&raw, "NV_SIGN_WINDOWS_THUMBPRINT")?)
    } else {
        cfg.thumbprint.clone()
    };

    let timestamp_url = if let Some(raw) = cli.timestamp_url.as_deref() {
        Some(validate_url_arg(raw, "--timestamp-url")?)
    } else if let Some((_, raw)) = resolve_first_env(env, &["NV_SIGN_WINDOWS_TIMESTAMP_URL"]) {
        Some(validate_url_arg(&raw, "NV_SIGN_WINDOWS_TIMESTAMP_URL")?)
    } else {
        cfg.timestamp_url.clone()
    };

    let any_input = pfx_path.is_some() || thumbprint.is_some() || pfx_password.is_some();
    if mode_cfg == SigningModeConfig::Auto && !any_input {
        return Ok(ResolvedWindowsSigning::Disabled);
    }

    if pfx_path.is_some() && thumbprint.is_some() {
        return Err(
            "Windows signing config is ambiguous: specify either PFX (`--pfx` / `NV_SIGN_WINDOWS_PFX`) OR certificate thumbprint (`--cert-thumbprint` / `NV_SIGN_WINDOWS_THUMBPRINT`), not both"
                .to_owned(),
        );
    }

    let cert = match (pfx_path, thumbprint) {
        (Some(path), None) => WindowsCertSource::Pfx { path, password: pfx_password },
        (None, Some(sha1)) => WindowsCertSource::Thumbprint { sha1 },
        (None, None) => {
            return Err(format!(
                "Windows Authenticode signing is required but no certificate is configured; pass `--pfx <PATH>` (or set `{pfx_env}`), OR pass `--cert-thumbprint <HEX>` (or set `NV_SIGN_WINDOWS_THUMBPRINT`)"
            ));
        }
        (Some(_), Some(_)) => unreachable!(),
    };

    if matches!(cert, WindowsCertSource::Thumbprint { .. })
        && matches!(cfg.tool, WindowsSignTool::Osslsigncode | WindowsSignTool::Rcodesign)
    {
        return Err(format!(
            "Windows certificate thumbprint signing requires `signtool` (not supported by `{}`)",
            cfg.tool.as_str()
        ));
    }

    if cfg.timestamp == Some(true) && timestamp_url.is_none() {
        return Err(
            "Windows RFC-3161 timestamping is enabled (`[signing.windows] timestamp = true`) but no timestamp server URL is configured; pass `--timestamp-url <URL>`, set `NV_SIGN_WINDOWS_TIMESTAMP_URL`, or set `[signing.windows].timestamp_url`"
                .to_owned(),
        );
    }

    Ok(ResolvedWindowsSigning::Authenticode(WindowsAuthenticodeConfig {
        requested_tool: cfg.tool,
        cert,
        timestamp_url,
        digest_algorithm: cfg.digest_algorithm.clone(),
        description: cfg.description.clone(),
        description_url: cfg.description_url.clone(),
    }))
}

/// Selects a concrete Windows signing tool using a pluggable `has_tool` probe.
pub(crate) fn select_windows_tool(
    cfg: &WindowsAuthenticodeConfig,
    is_windows_host: bool,
    has_tool: impl Fn(&str) -> bool,
) -> Result<ResolvedWindowsTool, String> {
    let candidates: Vec<ResolvedWindowsTool> = match cfg.requested_tool {
        WindowsSignTool::Signtool => vec![ResolvedWindowsTool::Signtool],
        WindowsSignTool::Osslsigncode => vec![ResolvedWindowsTool::Osslsigncode],
        WindowsSignTool::Rcodesign => vec![ResolvedWindowsTool::Rcodesign],
        WindowsSignTool::Auto => {
            if matches!(cfg.cert, WindowsCertSource::Thumbprint { .. }) {
                vec![ResolvedWindowsTool::Signtool]
            } else if is_windows_host {
                vec![
                    ResolvedWindowsTool::Signtool,
                    ResolvedWindowsTool::Osslsigncode,
                    ResolvedWindowsTool::Rcodesign,
                ]
            } else {
                vec![ResolvedWindowsTool::Osslsigncode, ResolvedWindowsTool::Rcodesign]
            }
        }
    };
    for tool in &candidates {
        if has_tool(tool.bin_name()) {
            return Ok(*tool);
        }
    }
    let tried: Vec<&str> = candidates.iter().map(|t| t.bin_name()).collect();
    Err(format!(
        "Windows Authenticode signing tool not found (checked: {}); install Windows SDK `signtool`, `osslsigncode`, or `rcodesign`",
        tried.join(", ")
    ))
}

/// Selects the deterministic planned tool for `--dry-run` output (never probes host PATH).
pub(crate) fn planned_windows_tool(cfg: &WindowsAuthenticodeConfig) -> ResolvedWindowsTool {
    match cfg.requested_tool {
        WindowsSignTool::Signtool => ResolvedWindowsTool::Signtool,
        WindowsSignTool::Osslsigncode => ResolvedWindowsTool::Osslsigncode,
        WindowsSignTool::Rcodesign => ResolvedWindowsTool::Rcodesign,
        WindowsSignTool::Auto => {
            if matches!(cfg.cert, WindowsCertSource::Thumbprint { .. }) || cfg!(windows) {
                ResolvedWindowsTool::Signtool
            } else {
                ResolvedWindowsTool::Osslsigncode
            }
        }
    }
}

/// Builds exact Authenticode sign + verify commands for `artifact` using `tool`.
///
/// For `osslsigncode`, writes to `staged_out` (caller atomically replaces `artifact`).
/// For `rcodesign`, `p12_password_file` (when `Some`) passes `--p12-password-file <file>`.
pub(crate) fn build_windows_sign_commands(
    cfg: &WindowsAuthenticodeConfig,
    tool: ResolvedWindowsTool,
    artifact: &Path,
    staged_out: &Path,
    p12_password_file: Option<&Path>,
) -> Result<Vec<ResolvedCommand>, String> {
    let mut cmds = Vec::new();
    match tool {
        ResolvedWindowsTool::Signtool => {
            let mut sign = ResolvedCommand::new("signtool");
            sign.args(["sign", "/fd", &cfg.digest_algorithm]);
            match &cfg.cert {
                WindowsCertSource::Pfx { path, password } => {
                    sign.args(["/f", &path.display().to_string()]);
                    if let Some(pw) = password {
                        sign.arg("/p");
                        sign.secret_arg(pw);
                    }
                }
                WindowsCertSource::Thumbprint { sha1 } => {
                    sign.args(["/sha1", sha1]);
                }
            }
            if let Some(tsa) = &cfg.timestamp_url {
                sign.args(["/tr", tsa, "/td", &cfg.digest_algorithm]);
            }
            if let Some(desc) = &cfg.description {
                sign.args(["/d", desc]);
            }
            if let Some(url) = &cfg.description_url {
                sign.args(["/du", url]);
            }
            sign.arg(artifact.display().to_string());
            cmds.push(sign);

            let mut verify = ResolvedCommand::new("signtool");
            verify.args(["verify", "/pa", "/v", &artifact.display().to_string()]);
            cmds.push(verify);
        }
        ResolvedWindowsTool::Osslsigncode => {
            let WindowsCertSource::Pfx { path, password } = &cfg.cert else {
                return Err("`osslsigncode` requires a `.pfx`/`.p12` certificate file".to_owned());
            };
            let mut sign = ResolvedCommand::new("osslsigncode");
            sign.args(["sign", "-pkcs12", &path.display().to_string()]);
            if let Some(pw) = password {
                sign.arg("-pass");
                sign.secret_arg(pw);
            }
            sign.args(["-h", &cfg.digest_algorithm]);
            if let Some(tsa) = &cfg.timestamp_url {
                sign.args(["-ts", tsa]);
            }
            if let Some(desc) = &cfg.description {
                sign.args(["-n", desc]);
            }
            if let Some(url) = &cfg.description_url {
                sign.args(["-i", url]);
            }
            sign.args([
                "-in",
                &artifact.display().to_string(),
                "-out",
                &staged_out.display().to_string(),
            ]);
            cmds.push(sign);

            let mut verify = ResolvedCommand::new("osslsigncode");
            verify.args(["verify", &artifact.display().to_string()]);
            cmds.push(verify);
        }
        ResolvedWindowsTool::Rcodesign => {
            let WindowsCertSource::Pfx { path, password } = &cfg.cert else {
                return Err("`rcodesign` requires a `.pfx`/`.p12` certificate file".to_owned());
            };
            let mut sign = ResolvedCommand::new("rcodesign");
            sign.args(["sign", "--p12-file", &path.display().to_string()]);
            if let Some(pw) = password {
                if let Some(pw_file) = p12_password_file {
                    sign.args(["--p12-password-file", &pw_file.display().to_string()]);
                } else {
                    sign.arg("--p12-password");
                    sign.secret_arg(pw);
                }
            }
            if let Some(tsa) = &cfg.timestamp_url {
                sign.args(["--timestamp-url", tsa]);
            }
            sign.arg(artifact.display().to_string());
            cmds.push(sign);
        }
    }
    Ok(cmds)
}

/// Executes Windows Authenticode signing on every binary in `artifacts`.
pub(crate) fn sign_windows_artifacts(
    config: &ResolvedWindowsSigning,
    artifacts: &[PathBuf],
    work_dir: &Path,
) -> Result<SigningOutcome, String> {
    let ResolvedWindowsSigning::Authenticode(cfg) = config else {
        return Ok(SigningOutcome {
            mode_label: config.mode_summary(),
            ..Default::default()
        });
    };
    if let WindowsCertSource::Pfx { path, .. } = &cfg.cert
        && !path.is_file()
    {
        return Err(format!("Windows PFX certificate not found at '{}'", path.display()));
    }
    let tool = select_windows_tool(cfg, cfg!(windows), |bin| find_tool_on_path(bin).is_some())?;
    let pw_file_guard = match (&cfg.cert, tool) {
        (WindowsCertSource::Pfx { password: Some(pw), .. }, ResolvedWindowsTool::Rcodesign) => {
            let name = format!(".nv-win-p12-pass-{}", std::process::id());
            Some(TempSecretFile::create(work_dir, &name, pw.expose_secret().as_bytes())?)
        }
        _ => None,
    };

    let empty_env = BTreeMap::new();
    let mut notes = Vec::new();
    for artifact in artifacts {
        if !artifact.is_file() {
            return Err(format!("Windows artifact to sign not found: '{}'", artifact.display()));
        }
        let staged = artifact.with_extension(format!(
            "{}.signed-tmp",
            artifact.extension().and_then(|e| e.to_str()).unwrap_or("bin")
        ));
        let cmds = build_windows_sign_commands(
            cfg,
            tool,
            artifact,
            &staged,
            pw_file_guard.as_ref().map(TempSecretFile::path),
        )?;
        match tool {
            ResolvedWindowsTool::Osslsigncode => {
                run_resolved_command(&cmds[0], &empty_env)?;
                fs::rename(&staged, artifact).map_err(|e| {
                    format!(
                        "failed to replace '{}' with signed output '{}': {e}",
                        artifact.display(),
                        staged.display()
                    )
                })?;
                if let Some(verify) = cmds.get(1) {
                    run_resolved_command(verify, &empty_env)?;
                }
            }
            _ => {
                for cmd in &cmds {
                    run_resolved_command(cmd, &empty_env)?;
                }
            }
        }
        notes.push(format!("signed ({}): {}", tool.bin_name(), artifact.display()));
    }
    drop(pw_file_guard);

    Ok(SigningOutcome {
        mode_label: config.mode_summary(),
        detached_signatures: Vec::new(),
        notes,
    })
}
