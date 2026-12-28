//! Android APK (`zipalign` + `apksigner`) and AAB (`jarsigner`) signing with release keystore
//! resolution and debug keystore fallback.
//!
//! Passwords are passed exclusively via `env:<VAR>` (`apksigner`) or `-storepass:env` (`jarsigner`),
//! never in argv or generated `build.gradle.kts` files.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use nativeview_cli::manifest::{AndroidArtifactFormat, NvManifest, SigningModeConfig};

use super::{
    resolve_first_env, resolve_path_from, resolve_secret_env, resolve_signing_mode,
    run_resolved_command, EnvLookup, ResolvedCommand, SecretValue, SigningCliArgs,
};

pub(crate) const ANDROID_DEBUG_ALIAS: &str = "androiddebugkey";
pub(crate) const ANDROID_DEBUG_PASS: &str = "android";

/// Resolved release Android keystore credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AndroidReleaseSigning {
    pub keystore: PathBuf,
    pub key_alias: String,
    pub store_password: SecretValue,
    pub key_password: SecretValue,
    pub format: AndroidArtifactFormat,
    pub v1_signing: Option<bool>,
    pub v2_signing: Option<bool>,
    pub v3_signing: Option<bool>,
    pub v4_signing: Option<bool>,
}

/// Complete resolved Android signing strategy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedAndroidSigning {
    /// Cached debug keystore fallback (`androiddebugkey` / `android`).
    Debug { keystore: PathBuf },
    /// Release keystore signing via `apksigner` (APK) or `jarsigner` (AAB).
    Release(AndroidReleaseSigning),
    /// Signing explicitly skipped (`--sign-mode disabled`).
    Disabled,
}

impl ResolvedAndroidSigning {
    pub(crate) fn mode_summary(&self) -> String {
        match self {
            Self::Debug { .. } => "debug keystore (androiddebugkey)".to_owned(),
            Self::Disabled => "disabled (unsigned)".to_owned(),
            Self::Release(rel) => {
                format!(
                    "release keystore ({}, alias={}, format={})",
                    rel.keystore.display(),
                    rel.key_alias,
                    rel.format.as_str()
                )
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn is_release(&self) -> bool {
        matches!(self, Self::Release(_))
    }
}

/// Resolves Android signing configuration from CLI flags, env vars, and `nativeview.toml`.
///
/// Release builds (`release_profile == true`) ALWAYS require release keystore credentials under
/// `auto` / `release` modes and NEVER silently fall back to the debug keystore. Pass
/// `--sign-mode disabled` for an explicitly unsigned release artifact or `--sign-mode adhoc`
/// to explicitly opt into debug keystore signing.
pub(crate) fn resolve_android_signing(
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    debug_keystore: PathBuf,
    release_profile: bool,
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<ResolvedAndroidSigning, String> {
    let mode_cfg = resolve_signing_mode(manifest, cli, env)?;
    match mode_cfg {
        SigningModeConfig::Disabled => return Ok(ResolvedAndroidSigning::Disabled),
        SigningModeConfig::Adhoc => {
            return Ok(ResolvedAndroidSigning::Debug { keystore: debug_keystore });
        }
        SigningModeConfig::Auto | SigningModeConfig::Release => {}
    }

    let cfg = &manifest.signing.android;
    let ks_env = cfg.keystore_env.as_deref().unwrap_or("NV_SIGN_ANDROID_KEYSTORE");
    let alias_env = cfg.key_alias_env.as_deref().unwrap_or("NV_SIGN_ANDROID_KEY_ALIAS");
    let store_pass_env =
        cfg.store_password_env.as_deref().unwrap_or("NV_SIGN_ANDROID_STORE_PASS");
    let key_pass_env = cfg.key_password_env.as_deref().unwrap_or("NV_SIGN_ANDROID_KEY_PASS");

    let keystore = cli
        .keystore
        .clone()
        .or_else(|| resolve_first_env(env, &[ks_env, "ANDROID_KEYSTORE_PATH"]).map(|(_, v)| PathBuf::from(v)))
        .or_else(|| cfg.keystore.as_deref().map(PathBuf::from))
        .map(|p| resolve_path_from(&p, base_dir));

    let key_alias = cli
        .key_alias
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| resolve_first_env(env, &[alias_env, "ANDROID_KEY_ALIAS"]).map(|(_, v)| v))
        .or_else(|| cfg.key_alias.clone());

    let store_password = resolve_secret_env(env, &[store_pass_env, "ANDROID_KEYSTORE_PASS"]);
    let explicit_key_password = resolve_secret_env(env, &[key_pass_env, "ANDROID_KEY_PASS"]);

    let any_release_input = keystore.is_some()
        || key_alias.is_some()
        || store_password.is_some()
        || explicit_key_password.is_some();

    let require_release = mode_cfg == SigningModeConfig::Release
        || release_profile
        || (any_release_input && (cli.keystore.is_some() || cli.key_alias.is_some()));

    if !require_release {
        return Ok(ResolvedAndroidSigning::Debug { keystore: debug_keystore });
    }

    let mut missing = Vec::new();
    if keystore.is_none() {
        missing.push(format!("keystore (--keystore / {ks_env} / [signing.android].keystore)"));
    }
    if key_alias.is_none() {
        missing.push(format!("key alias (--key-alias / {alias_env} / [signing.android].key_alias)"));
    }
    if store_password.is_none() {
        missing.push(format!("keystore password (env {store_pass_env})"));
    }
    if !missing.is_empty() {
        return Err(format!(
            "Android release signing is incomplete (refusing to fall back to debug keystore); missing: {}. \
             Provide release credentials, pass `--sign-mode disabled` for an unsigned release artifact, \
             or pass `--sign-mode adhoc` for local debug signing.",
            missing.join("; ")
        ));
    }

    let (Some(keystore), Some(key_alias), Some(store_pw)) = (keystore, key_alias, store_password)
    else {
        return Err("Android release signing credentials incomplete".to_owned());
    };
    let key_pw = explicit_key_password.unwrap_or_else(|| store_pw.clone());
    Ok(ResolvedAndroidSigning::Release(AndroidReleaseSigning {
        keystore,
        key_alias,
        store_password: store_pw,
        key_password: key_pw,
        format: cfg.format,
        v1_signing: cfg.v1_signing,
        v2_signing: cfg.v2_signing,
        v3_signing: cfg.v3_signing,
        v4_signing: cfg.v4_signing,
    }))
}

fn push_scheme_flag(cmd: &mut ResolvedCommand, flag: &str, val: Option<bool>) {
    if let Some(enabled) = val {
        cmd.args([flag, if enabled { "true" } else { "false" }]);
    }
}

/// Builds the exact `zipalign` + `apksigner sign` + `apksigner verify` commands for an Android APK.
pub(crate) fn build_android_apk_sign_commands(
    config: &ResolvedAndroidSigning,
    zipalign_bin: &Path,
    apksigner_bin: &Path,
    unsigned_apk: &Path,
    aligned_apk: &Path,
    output_apk: &Path,
) -> Vec<ResolvedCommand> {
    let mut cmds = Vec::new();

    let mut align = ResolvedCommand::new(zipalign_bin.display().to_string());
    align.args([
        "-P",
        "16",
        "-f",
        "4",
        &unsigned_apk.display().to_string(),
        &aligned_apk.display().to_string(),
    ]);
    cmds.push(align);

    match config {
        ResolvedAndroidSigning::Disabled => return cmds,
        ResolvedAndroidSigning::Debug { keystore } => {
            let mut sign = ResolvedCommand::new(apksigner_bin.display().to_string());
            sign.args([
                "sign",
                "--ks",
                &keystore.display().to_string(),
                "--ks-key-alias",
                ANDROID_DEBUG_ALIAS,
                "--ks-pass",
                &format!("pass:{ANDROID_DEBUG_PASS}"),
                "--key-pass",
                &format!("pass:{ANDROID_DEBUG_PASS}"),
                "--out",
                &output_apk.display().to_string(),
                &aligned_apk.display().to_string(),
            ]);
            cmds.push(sign);
        }
        ResolvedAndroidSigning::Release(rel) => {
            let mut sign = ResolvedCommand::new(apksigner_bin.display().to_string());
            sign.args([
                "sign",
                "--ks",
                &rel.keystore.display().to_string(),
                "--ks-key-alias",
                &rel.key_alias,
                "--ks-pass",
                "env:NV_APKSIGNER_KS_PASS",
                "--key-pass",
                "env:NV_APKSIGNER_KEY_PASS",
            ]);
            push_scheme_flag(&mut sign, "--v1-signing-enabled", rel.v1_signing);
            push_scheme_flag(&mut sign, "--v2-signing-enabled", rel.v2_signing);
            push_scheme_flag(&mut sign, "--v3-signing-enabled", rel.v3_signing);
            push_scheme_flag(&mut sign, "--v4-signing-enabled", rel.v4_signing);
            sign.args(["--out", &output_apk.display().to_string(), &aligned_apk.display().to_string()]);
            sign.env_secret("NV_APKSIGNER_KS_PASS", rel.store_password.clone());
            sign.env_secret("NV_APKSIGNER_KEY_PASS", rel.key_password.clone());
            cmds.push(sign);
        }
    }

    let mut verify = ResolvedCommand::new(apksigner_bin.display().to_string());
    verify.args(["verify", "--print-certs", &output_apk.display().to_string()]);
    cmds.push(verify);
    cmds
}

/// Builds the exact `jarsigner` sign + verify commands for an Android App Bundle (`.aab`).
pub(crate) fn build_android_aab_sign_commands(
    rel: &AndroidReleaseSigning,
    jarsigner_bin: &Path,
    aab_path: &Path,
) -> Vec<ResolvedCommand> {
    let mut sign = ResolvedCommand::new(jarsigner_bin.display().to_string());
    sign.args([
        "-sigalg",
        "SHA256withRSA",
        "-digestalg",
        "SHA-256",
        "-keystore",
        &rel.keystore.display().to_string(),
        "-storepass:env",
        "NV_JARSIGNER_STORE_PASS",
        "-keypass:env",
        "NV_JARSIGNER_KEY_PASS",
        &aab_path.display().to_string(),
        &rel.key_alias,
    ]);
    sign.env_secret("NV_JARSIGNER_STORE_PASS", rel.store_password.clone());
    sign.env_secret("NV_JARSIGNER_KEY_PASS", rel.key_password.clone());

    let mut verify = ResolvedCommand::new(jarsigner_bin.display().to_string());
    verify.args(["-verify", "-strict", &aab_path.display().to_string()]);

    vec![sign, verify]
}

/// Executes `zipalign` + `apksigner` sign/verify for an APK with JDK environment variables applied.
pub(crate) fn execute_android_apk_signing(
    config: &ResolvedAndroidSigning,
    zipalign_bin: &Path,
    apksigner_bin: &Path,
    unsigned_apk: &Path,
    aligned_apk: &Path,
    output_apk: &Path,
    jdk_env: &BTreeMap<String, String>,
) -> Result<(), String> {
    if let ResolvedAndroidSigning::Release(rel) = config
        && !rel.keystore.is_file()
    {
        return Err(format!("Android release keystore not found at '{}'", rel.keystore.display()));
    }
    let cmds = build_android_apk_sign_commands(
        config,
        zipalign_bin,
        apksigner_bin,
        unsigned_apk,
        aligned_apk,
        output_apk,
    );
    for cmd in &cmds {
        run_resolved_command(cmd, jdk_env)?;
    }
    if matches!(config, ResolvedAndroidSigning::Disabled) {
        std::fs::copy(aligned_apk, output_apk).map_err(|e| {
            format!(
                "failed to copy aligned unsigned APK '{}' -> '{}': {e}",
                aligned_apk.display(),
                output_apk.display()
            )
        })?;
    }
    Ok(())
}

/// Verifies an already-signed `.aab` strictly via `jarsigner -verify -strict`.
pub(crate) fn verify_android_aab_signature(
    jarsigner_bin: &Path,
    aab_path: &Path,
    jdk_env: &BTreeMap<String, String>,
) -> Result<(), String> {
    let mut verify = ResolvedCommand::new(jarsigner_bin.display().to_string());
    verify.args(["-verify", "-strict", &aab_path.display().to_string()]);
    run_resolved_command(&verify, jdk_env)
}

/// Executes `jarsigner` sign + verify for an Android App Bundle (`.aab`).
pub(crate) fn execute_android_aab_signing(
    rel: &AndroidReleaseSigning,
    jarsigner_bin: &Path,
    aab_path: &Path,
    jdk_env: &BTreeMap<String, String>,
) -> Result<(), String> {
    if !rel.keystore.is_file() {
        return Err(format!("Android release keystore not found at '{}'", rel.keystore.display()));
    }
    for cmd in &build_android_aab_sign_commands(rel, jarsigner_bin, aab_path) {
        run_resolved_command(cmd, jdk_env)?;
    }
    Ok(())
}

/// All Gradle signing environment variables scrubbed before applying resolved credentials so
/// ambient shell `NV_GRADLE_KEYSTORE*` variables can never hijack signing mode.
pub(crate) const GRADLE_SIGNING_ENV_KEYS: &[&str] = &[
    "NV_GRADLE_KEYSTORE",
    "NV_GRADLE_KEY_ALIAS",
    "NV_GRADLE_STORE_PASS",
    "NV_GRADLE_KEY_PASS",
    "NV_GRADLE_DISABLE_SIGNING",
];

/// Returns environment variables injected into Compose `gradlew` for signing (`Release` secrets or
/// `NV_GRADLE_DISABLE_SIGNING=1` for explicitly unsigned builds) so zero secrets are written into
/// the cached `build.gradle.kts`.
pub(crate) fn gradle_release_signing_env(
    config: &ResolvedAndroidSigning,
) -> Vec<(String, String)> {
    match config {
        ResolvedAndroidSigning::Release(rel) => vec![
            ("NV_GRADLE_KEYSTORE".to_owned(), rel.keystore.display().to_string()),
            ("NV_GRADLE_KEY_ALIAS".to_owned(), rel.key_alias.clone()),
            ("NV_GRADLE_STORE_PASS".to_owned(), rel.store_password.expose_secret().to_owned()),
            ("NV_GRADLE_KEY_PASS".to_owned(), rel.key_password.expose_secret().to_owned()),
        ],
        ResolvedAndroidSigning::Disabled => {
            vec![("NV_GRADLE_DISABLE_SIGNING".to_owned(), "1".to_owned())]
        }
        ResolvedAndroidSigning::Debug { .. } => Vec::new(),
    }
}

/// Scrubs any inherited `NV_GRADLE_*` signing variables from `cmd` and applies the exact resolved
/// signing environment from [`gradle_release_signing_env`].
pub(crate) fn apply_gradle_signing_env(
    cmd: &mut std::process::Command,
    config: &ResolvedAndroidSigning,
) {
    for key in GRADLE_SIGNING_ENV_KEYS {
        cmd.env_remove(key);
    }
    for (k, v) in gradle_release_signing_env(config) {
        cmd.env(k, v);
    }
}
