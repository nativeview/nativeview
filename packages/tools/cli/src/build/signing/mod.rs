//! Unified cross-platform application code signing for Apple (macOS & iOS), Android, Windows, and Linux.
//!
//! Design guarantees:
//! - Zero hardcoded secrets, credentials, personal identities, or private endpoints.
//! - Secrets live inside [`SecretValue`], whose `Debug`/`Display` implementations always emit
//!   `<redacted:ENV_VAR>` so passwords/passphrases/tokens can never leak into logs, plans, or errors.
//! - Pure [`EnvLookup`] injection lets every platform resolver and dry-run formatter be tested
//!   deterministically without mutating process-global environment variables.

pub(crate) mod android;
pub(crate) mod apple;
pub(crate) mod apple_staged;
pub(crate) mod linux;
pub(crate) mod plan;
pub(crate) mod windows;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use clap::Args;
use nativeview_cli::manifest::{NvManifest, SigningModeConfig};

#[cfg(test)]
pub(crate) use crate::net::MapEnv;
pub(crate) use crate::net::{EnvLookup, OsEnv, SecretValue};

/// Shared CLI code-signing flags flattened into `nv build` and `nv run`.
#[derive(Debug, Default, Clone, PartialEq, Eq, Args)]
pub(crate) struct SigningCliArgs {
    /// Code signing mode (`auto`, `adhoc`, `release`, `disabled`; env: `NV_SIGN_MODE`).
    #[arg(long, value_name = "MODE")]
    pub sign_mode: Option<String>,
    /// Apple signing identity name or SHA-1 hash (`"-"` for ad-hoc; env: `NV_SIGN_APPLE_IDENTITY`).
    #[arg(long, value_name = "IDENTITY")]
    pub sign_identity: Option<String>,
    /// Apple provisioning profile path (`.provisionprofile` / `.mobileprovision`; env: `NV_SIGN_APPLE_PROVISIONING_PROFILE`).
    #[arg(long, value_name = "PATH")]
    pub provisioning_profile: Option<PathBuf>,
    /// Submit signed macOS bundle to Apple notarization (`xcrun notarytool`) and staple ticket (env: `NV_SIGN_APPLE_NOTARIZE=1`).
    #[arg(long, default_value_t = false)]
    pub notarize: bool,
    /// Android release keystore path (`.jks` / `.keystore` / `.p12`; env: `NV_SIGN_ANDROID_KEYSTORE`).
    #[arg(long, value_name = "PATH")]
    pub keystore: Option<PathBuf>,
    /// Android release keystore key alias (env: `NV_SIGN_ANDROID_KEY_ALIAS`).
    #[arg(long, value_name = "ALIAS")]
    pub key_alias: Option<String>,
    /// Windows Authenticode `.pfx` / `.p12` certificate path (env: `NV_SIGN_WINDOWS_PFX`).
    #[arg(long, value_name = "PATH")]
    pub pfx: Option<PathBuf>,
    /// Windows certificate store SHA-1 / SHA-256 thumbprint for `signtool` (env: `NV_SIGN_WINDOWS_THUMBPRINT`).
    #[arg(long, value_name = "HEX")]
    pub cert_thumbprint: Option<String>,
    /// RFC-3161 timestamp server URL for Windows Authenticode signing (env: `NV_SIGN_WINDOWS_TIMESTAMP_URL`).
    #[arg(long, value_name = "URL")]
    pub timestamp_url: Option<String>,
    /// Linux GPG key ID or fingerprint for detached signing (env: `NV_SIGN_LINUX_GPG_KEY`).
    #[arg(long, value_name = "KEY_ID")]
    pub gpg_key: Option<String>,
}

/// A signing or verification subprocess invocation with redacted display representation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedCommand {
    pub program: String,
    pub args: Vec<String>,
    pub display_args: Vec<String>,
    pub env_secrets: Vec<(String, SecretValue)>,
    pub stdin_secret: Option<SecretValue>,
}

impl ResolvedCommand {
    pub(crate) fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            display_args: Vec::new(),
            env_secrets: Vec::new(),
            stdin_secret: None,
        }
    }

    pub(crate) fn arg(&mut self, value: impl Into<String>) -> &mut Self {
        let s = value.into();
        self.args.push(s.clone());
        self.display_args.push(s);
        self
    }

    pub(crate) fn args<I, S>(&mut self, values: I) -> &mut Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for v in values {
            self.arg(v);
        }
        self
    }

    /// Appends an argv entry whose secret value is never shown in `display_args` or error output.
    pub(crate) fn secret_arg(&mut self, secret: &SecretValue) -> &mut Self {
        self.args.push(secret.expose_secret().to_owned());
        self.display_args.push(secret.redacted_placeholder());
        self
    }

    /// Appends a key=secret style argv entry (e.g. `pass:<secret>`) with redacted display.
    #[allow(dead_code)]
    pub(crate) fn prefixed_secret_arg(&mut self, prefix: &str, secret: &SecretValue) -> &mut Self {
        self.args.push(format!("{prefix}{}", secret.expose_secret()));
        self.display_args.push(format!("{prefix}{}", secret.redacted_placeholder()));
        self
    }

    /// Passes a secret via a dedicated child environment variable (never in argv).
    pub(crate) fn env_secret(&mut self, var: impl Into<String>, secret: SecretValue) -> &mut Self {
        self.env_secrets.push((var.into(), secret));
        self
    }

    /// Feeds a secret via stdin (e.g. `gpg --passphrase-fd 0`), never in argv.
    pub(crate) fn stdin_secret(&mut self, secret: SecretValue) -> &mut Self {
        self.stdin_secret = Some(secret);
        self
    }

    /// Formats the command safely for logs, dry-run plans, and error messages (zero secrets).
    pub(crate) fn format_redacted(&self) -> String {
        if self.display_args.is_empty() {
            self.program.clone()
        } else {
            format!("{} {}", self.program, self.display_args.join(" "))
        }
    }
}

/// Summary of a completed signing operation.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct SigningOutcome {
    pub mode_label: String,
    pub detached_signatures: Vec<PathBuf>,
    pub notes: Vec<String>,
}

/// Drop-guarded temporary file (mode `0o600` on Unix) used for transient secret files or plists.
pub(crate) struct TempSecretFile(Option<PathBuf>);

impl TempSecretFile {
    pub(crate) fn create(dir: &Path, name: &str, content: &[u8]) -> Result<Self, String> {
        fs::create_dir_all(dir)
            .map_err(|e| format!("failed to create '{}': {e}", dir.display()))?;
        let path = dir.join(name);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&path)
                .map_err(|e| format!("failed to create '{}': {e}", path.display()))?;
            file.write_all(content)
                .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
        }
        #[cfg(not(unix))]
        {
            fs::write(&path, content)
                .map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
        }
        Ok(Self(Some(path)))
    }

    pub(crate) fn path(&self) -> &Path {
        self.0.as_deref().expect("TempSecretFile active")
    }
}

impl Drop for TempSecretFile {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_file(p);
        }
    }
}

/// Resolves the effective [`SigningModeConfig`] with precedence:
/// `--sign-mode` > `NV_SIGN_MODE` > `manifest.signing.mode`.
pub(crate) fn resolve_signing_mode(
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    env: &dyn EnvLookup,
) -> Result<SigningModeConfig, String> {
    if let Some(raw) = cli.sign_mode.as_deref() {
        return SigningModeConfig::parse(raw)
            .map_err(|e| format!("invalid --sign-mode: {e}"));
    }
    if let Some(raw) = env.get_var("NV_SIGN_MODE") {
        return SigningModeConfig::parse(&raw)
            .map_err(|e| format!("invalid NV_SIGN_MODE: {e}"));
    }
    Ok(manifest.signing.mode)
}

/// Resolves a candidate list of env var names, returning the first non-empty `(var_name, value)`.
pub(crate) fn resolve_first_env(env: &dyn EnvLookup, names: &[&str]) -> Option<(String, String)> {
    for &name in names {
        if let Some(val) = env.get_var(name) {
            return Some((name.to_owned(), val.trim().to_owned()));
        }
    }
    None
}

/// Resolves a secret from the first non-empty env var in `names` (without trimming internal spaces).
pub(crate) fn resolve_secret_env(env: &dyn EnvLookup, names: &[&str]) -> Option<SecretValue> {
    for &name in names {
        if let Some(val) = env.get_var(name) {
            return Some(SecretValue::new(name, val));
        }
    }
    None
}

/// Parses a truthy boolean env flag (`1`, `true`, `yes`, `on`).
pub(crate) fn env_flag_enabled(env: &dyn EnvLookup, key: &str) -> bool {
    env.get_var(key).is_some_and(|v| {
        let t = v.trim();
        t == "1"
            || t.eq_ignore_ascii_case("true")
            || t.eq_ignore_ascii_case("yes")
            || t.eq_ignore_ascii_case("on")
    })
}

/// Resolves a relative path from `base_dir` (e.g. `app.manifest_dir`), preserving absolute paths.
pub(crate) fn resolve_path_from(raw: &Path, base_dir: &Path) -> PathBuf {
    if raw.is_absolute() { raw.to_path_buf() } else { base_dir.join(raw) }
}

/// Probes whether `program` exists on `PATH` (or as a direct executable path).
pub(crate) fn find_tool_on_path(program: &str) -> Option<PathBuf> {
    let direct = Path::new(program);
    if direct.components().count() > 1 {
        return direct.is_file().then(|| direct.to_path_buf());
    }
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        let cand = dir.join(program);
        if cand.is_file() {
            return Some(cand);
        }
        if cfg!(windows) {
            for ext in [".exe", ".cmd", ".bat"] {
                let win_cand = dir.join(format!("{program}{ext}"));
                if win_cand.is_file() {
                    return Some(win_cand);
                }
            }
        }
    }
    None
}

fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    !n.is_empty() && h.len() >= n.len() && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn format_command_failure_detail(stdout: &str, stderr: &str) -> String {
    let out = stdout.trim();
    let err = stderr.trim();
    match (out.is_empty(), err.is_empty()) {
        (true, true) => String::new(),
        (false, true) => out.to_owned(),
        (true, false) => err.to_owned(),
        (false, false) => {
            // Keep stderr plus diagnostic lines and the tail of stdout so tools like
            // `xcodebuild` (which emit compiler/linker/signing errors on stdout and only
            // a summary on stderr) never lose their actual failure reason.
            const MAX_DIAGNOSTIC_LINES: usize = 60;
            const MAX_TAIL_LINES: usize = 80;
            let lines: Vec<&str> = out.lines().collect();
            let diag: Vec<&str> = lines
                .iter()
                .copied()
                .filter(|line| {
                    [
                        "error:",
                        "fatal error:",
                        "undefined symbol",
                        "duplicate symbol",
                        "ld:",
                        "provisioning",
                        "code sign",
                        "signing for ",
                        "failed with exit code",
                    ]
                    .iter()
                    .any(|needle| contains_ascii_ci(line, needle))
                })
                .collect();
            let tail_start = lines.len().saturating_sub(MAX_TAIL_LINES);
            let mut detail = String::from(err);
            if !diag.is_empty() {
                detail.push_str("\n--- stdout diagnostics ---\n");
                for line in diag.iter().take(MAX_DIAGNOSTIC_LINES) {
                    detail.push_str(line);
                    detail.push('\n');
                }
            }
            detail.push_str("\n--- stdout tail ---\n");
            for line in &lines[tail_start..] {
                detail.push_str(line);
                detail.push('\n');
            }
            detail.trim_end().to_owned()
        }
    }
}

/// Executes a [`ResolvedCommand`], attaching secret env vars and optional stdin secret, and
/// reporting only the redacted command line on failure.
pub(crate) fn run_resolved_command(
    spec: &ResolvedCommand,
    extra_env: &BTreeMap<String, String>,
) -> Result<(), String> {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args);
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    for (k, secret) in &spec.env_secrets {
        cmd.env(k, secret.expose_secret());
    }
    let output = if let Some(ref secret) = spec.stdin_secret {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("failed to spawn `{}`: {e}", spec.format_redacted()))?;
        if let Some(mut stdin) = child.stdin.take() {
            let mut payload = secret.expose_secret().as_bytes().to_vec();
            payload.push(b'\n');
            stdin.write_all(&payload).map_err(|e| {
                format!("failed to pass secret stdin to `{}`: {e}", spec.format_redacted())
            })?;
        }
        child
            .wait_with_output()
            .map_err(|e| format!("failed waiting for `{}`: {e}", spec.format_redacted()))?
    } else {
        cmd.output()
            .map_err(|e| format!("failed to run `{}`: {e}", spec.format_redacted()))?
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = format_command_failure_detail(&stdout, &stderr);
        let redacted = spec.format_redacted();
        return Err(if detail.is_empty() {
            format!("`{redacted}` failed with {}", output.status)
        } else {
            format!("`{redacted}` failed with {}: {detail}", output.status)
        });
    }
    Ok(())
}

#[cfg(test)]
mod failure_detail_tests {
    use super::format_command_failure_detail;

    #[test]
    fn preserves_stdout_diagnostics_when_stderr_is_non_empty() {
        let stdout = "Build settings...\nld: Undefined symbols for architecture arm64:\n  \"_foo\", referenced from:\nerror: linker command failed with exit code 1\n";
        let stderr = "** ARCHIVE FAILED **\n";
        let detail = format_command_failure_detail(stdout, stderr);
        assert!(detail.contains("** ARCHIVE FAILED **"), "{detail}");
        assert!(detail.contains("stdout diagnostics"), "{detail}");
        assert!(detail.contains("Undefined symbols"), "{detail}");
        assert!(detail.contains("linker command failed"), "{detail}");
    }

    #[test]
    fn falls_back_cleanly_when_either_stream_is_empty() {
        assert_eq!(format_command_failure_detail("", ""), "");
        assert_eq!(format_command_failure_detail("only out\n", "  "), "only out");
        assert_eq!(format_command_failure_detail(" ", "only err\n"), "only err");
    }
}
