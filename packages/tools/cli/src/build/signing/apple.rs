//! Apple (macOS, iOS Simulator, iOS Device, XCFramework) code signing, provisioning profile
//! embedding, entitlements linting, notarization (`xcrun notarytool`), and stapling (`xcrun stapler`).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::UNIX_EPOCH;

use nativeview_cli::manifest::{NvManifest, SigningModeConfig};

use super::{
    env_flag_enabled, resolve_first_env, resolve_path_from, resolve_secret_env,
    resolve_signing_mode, run_resolved_command, EnvLookup, ResolvedCommand, SecretValue,
    SigningCliArgs, SigningOutcome, TempSecretFile,
};

/// Apple signing target flavor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApplePlatform {
    Macos,
    IosSim,
    #[allow(dead_code)]
    IosDevice,
    Xcframework,
}

/// Resolved Apple signing mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ResolvedAppleMode {
    /// Ad-hoc signing (`codesign --force --sign -`).
    Adhoc,
    /// Real certificate signing (`Developer ID Application`, `Apple Development`, etc.).
    Certificate {
        identity: String,
        hardened_runtime: bool,
        timestamp: bool,
        keychain: Option<PathBuf>,
    },
    /// Signing explicitly skipped (`--sign-mode disabled`).
    Disabled,
}

/// Resolved authentication credentials for `xcrun notarytool submit`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AppleNotarizeAuth {
    KeychainProfile(String),
    ApiKey { key_path: PathBuf, key_id: String, issuer: String },
    AppleId { apple_id: String, team_id: String, password: SecretValue },
}

/// Resolved Apple notarization & stapling settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedAppleNotarize {
    pub auth: AppleNotarizeAuth,
    pub staple: bool,
}

/// Complete resolved Apple signing configuration for a single build/export invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResolvedAppleSigning {
    pub platform: ApplePlatform,
    pub mode: ResolvedAppleMode,
    pub team_id: Option<String>,
    pub provisioning_profile: Option<PathBuf>,
    pub entitlements_file: Option<PathBuf>,
    pub notarize: Option<ResolvedAppleNotarize>,
}

impl ResolvedAppleSigning {
    pub(crate) fn mode_summary(&self) -> String {
        match &self.mode {
            ResolvedAppleMode::Adhoc => "ad-hoc (-)".to_owned(),
            ResolvedAppleMode::Disabled => "disabled".to_owned(),
            ResolvedAppleMode::Certificate { identity, hardened_runtime, timestamp, .. } => {
                let mut flags = Vec::new();
                if *hardened_runtime {
                    flags.push("hardened-runtime");
                }
                if *timestamp {
                    flags.push("timestamp");
                }
                if self.notarize.is_some() {
                    flags.push("notarize");
                }
                if flags.is_empty() {
                    format!("certificate ({identity})")
                } else {
                    format!("certificate ({identity}; {})", flags.join(", "))
                }
            }
        }
    }
}

fn resolve_team_id(
    manifest: &NvManifest,
    cli_team: Option<&str>,
    env: &dyn EnvLookup,
) -> Option<String> {
    cli_team
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| resolve_first_env(env, &["NV_SIGN_APPLE_TEAM_ID", "NV_APPLE_TEAM_ID"]).map(|(_, v)| v))
        .or_else(|| manifest.signing.apple.team_id.clone())
        .or_else(|| manifest.apple.team_id.clone())
}

fn resolve_notarize(
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    base_dir: &Path,
    team_id: Option<&str>,
    env: &dyn EnvLookup,
) -> Result<Option<ResolvedAppleNotarize>, String> {
    let cfg = manifest.signing.apple.notarize.as_ref();
    let enabled = cli.notarize
        || env_flag_enabled(env, "NV_SIGN_APPLE_NOTARIZE")
        || cfg.is_some_and(|c| c.enabled);
    if !enabled {
        return Ok(None);
    }

    let staple = cfg.is_none_or(|c| c.staple);
    let profile = resolve_first_env(env, &["NV_SIGN_APPLE_NOTARY_PROFILE"])
        .map(|(_, v)| v)
        .or_else(|| cfg.and_then(|c| c.keychain_profile.clone()));
    if let Some(keychain_profile) = profile {
        return Ok(Some(ResolvedAppleNotarize {
            auth: AppleNotarizeAuth::KeychainProfile(keychain_profile),
            staple,
        }));
    }

    let api_key_path_env = cfg
        .and_then(|c| c.api_key_path_env.as_deref())
        .unwrap_or("NV_SIGN_APPLE_API_KEY_PATH");
    let api_key_id_env = cfg
        .and_then(|c| c.api_key_id_env.as_deref())
        .unwrap_or("NV_SIGN_APPLE_API_KEY_ID");
    let api_issuer_env = cfg
        .and_then(|c| c.api_issuer_env.as_deref())
        .unwrap_or("NV_SIGN_APPLE_API_ISSUER");
    let api_key_path = env.get_var(api_key_path_env);
    let api_key_id = env.get_var(api_key_id_env);
    let api_issuer = env.get_var(api_issuer_env);
    if api_key_path.is_some() || api_key_id.is_some() || api_issuer.is_some() {
        if let (Some(key_path), Some(key_id), Some(issuer)) =
            (api_key_path, api_key_id, api_issuer)
        {
            return Ok(Some(ResolvedAppleNotarize {
                auth: AppleNotarizeAuth::ApiKey {
                    key_path: resolve_path_from(Path::new(&key_path), base_dir),
                    key_id: key_id.trim().to_owned(),
                    issuer: issuer.trim().to_owned(),
                },
                staple,
            }));
        }
        let mut missing = Vec::new();
        if env.get_var(api_key_path_env).is_none() {
            missing.push(api_key_path_env);
        }
        if env.get_var(api_key_id_env).is_none() {
            missing.push(api_key_id_env);
        }
        if env.get_var(api_issuer_env).is_none() {
            missing.push(api_issuer_env);
        }
        return Err(format!(
            "Apple notarization API key auth is incomplete; set missing env var(s): {}",
            missing.join(", ")
        ));
    }

    let apple_id_env = cfg.and_then(|c| c.apple_id_env.as_deref()).unwrap_or("NV_SIGN_APPLE_ID");
    let password_env =
        cfg.and_then(|c| c.password_env.as_deref()).unwrap_or("NV_SIGN_APPLE_PASSWORD");
    let apple_id = resolve_first_env(env, &[apple_id_env, "APPLE_ID"]).map(|(_, v)| v);
    let password = resolve_secret_env(env, &[password_env, "APPLE_APP_SPECIFIC_PASSWORD"]);
    let resolved_team = cfg
        .and_then(|c| c.team_id.as_deref())
        .or(team_id)
        .map(str::to_owned);
    if let (Some(apple_id), Some(team_id), Some(password)) = (apple_id, resolved_team, password) {
        return Ok(Some(ResolvedAppleNotarize {
            auth: AppleNotarizeAuth::AppleId { apple_id, team_id, password },
            staple,
        }));
    }

    Err(format!(
        "Apple notarization is enabled but credentials are missing: configure `NV_SIGN_APPLE_NOTARY_PROFILE` (or `[signing.apple.notarize].keychain_profile`), OR App Store Connect API key (`{api_key_path_env}`, `{api_key_id_env}`, `{api_issuer_env}`), OR Apple ID (`{apple_id_env}`, `{password_env}`, and Apple Team ID)"
    ))
}

/// Resolves Apple signing configuration from CLI flags, environment variables, and `nativeview.toml`.
pub(crate) fn resolve_apple_signing(
    manifest: &NvManifest,
    cli: &SigningCliArgs,
    cli_team: Option<&str>,
    platform: ApplePlatform,
    release: bool,
    base_dir: &Path,
    env: &dyn EnvLookup,
) -> Result<ResolvedAppleSigning, String> {
    let mode_cfg = resolve_signing_mode(manifest, cli, env)?;
    let team_id = resolve_team_id(manifest, cli_team, env);

    let provisioning_profile = cli
        .provisioning_profile
        .clone()
        .or_else(|| {
            resolve_first_env(
                env,
                &["NV_SIGN_APPLE_PROVISIONING_PROFILE", "NV_SIGN_APPLE_PROFILE"],
            )
            .map(|(_, v)| PathBuf::from(v))
        })
        .or_else(|| manifest.signing.apple.provisioning_profile.as_deref().map(PathBuf::from))
        .map(|p| resolve_path_from(&p, base_dir));

    let entitlements_file = manifest
        .signing
        .apple
        .entitlements_file
        .as_deref()
        .map(|p| resolve_path_from(Path::new(p), base_dir));

    let keychain = resolve_first_env(env, &["NV_SIGN_APPLE_KEYCHAIN"])
        .map(|(_, v)| PathBuf::from(v))
        .or_else(|| manifest.signing.apple.keychain.as_deref().map(PathBuf::from))
        .map(|p| resolve_path_from(&p, base_dir));

    let identity_env = manifest
        .signing
        .apple
        .identity_env
        .as_deref()
        .unwrap_or("NV_SIGN_APPLE_IDENTITY");
    let raw_identity = cli
        .sign_identity
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| resolve_first_env(env, &[identity_env, "APPLE_SIGNING_IDENTITY"]).map(|(_, v)| v))
        .or_else(|| manifest.signing.apple.identity.clone());

    let mode = match mode_cfg {
        SigningModeConfig::Disabled => ResolvedAppleMode::Disabled,
        SigningModeConfig::Adhoc => ResolvedAppleMode::Adhoc,
        SigningModeConfig::Release => {
            let Some(id) = raw_identity.filter(|id| id != "-") else {
                return Err(format!(
                    "Apple release signing is required (`mode = \"release\"`) but no signing identity is configured; pass `--sign-identity <IDENTITY>`, set `{identity_env}` (or `APPLE_SIGNING_IDENTITY`), or configure `[signing.apple].identity` in nativeview.toml"
                ));
            };
            let is_macos = platform == ApplePlatform::Macos;
            let hardened_runtime =
                manifest.signing.apple.hardened_runtime.unwrap_or(is_macos);
            let timestamp = manifest.signing.apple.timestamp.unwrap_or(true);
            ResolvedAppleMode::Certificate { identity: id, hardened_runtime, timestamp, keychain }
        }
        SigningModeConfig::Auto => match raw_identity {
            Some(id) if id != "-" => {
                let is_macos = platform == ApplePlatform::Macos;
                let default_hardened = is_macos && (release || id.contains("Developer ID"));
                let hardened_runtime =
                    manifest.signing.apple.hardened_runtime.unwrap_or(default_hardened);
                let timestamp = manifest.signing.apple.timestamp.unwrap_or(true);
                ResolvedAppleMode::Certificate {
                    identity: id,
                    hardened_runtime,
                    timestamp,
                    keychain,
                }
            }
            _ => ResolvedAppleMode::Adhoc,
        },
    };

    let notarize = match platform {
        ApplePlatform::Macos => resolve_notarize(manifest, cli, base_dir, team_id.as_deref(), env)?,
        _ if cli.notarize => {
            return Err(format!("`--notarize` is only supported for macOS `.app` bundles (not {platform:?})"));
        }
        _ => None,
    };

    if notarize.is_some() {
        match &mode {
            ResolvedAppleMode::Certificate { hardened_runtime: true, timestamp: true, .. } => {}
            ResolvedAppleMode::Certificate { hardened_runtime: false, .. } => {
                return Err("Apple notarization requires Hardened Runtime (`[signing.apple] hardened_runtime = true`)".to_owned());
            }
            ResolvedAppleMode::Certificate { timestamp: false, .. } => {
                return Err("Apple notarization requires a secure RFC-3161 timestamp (`[signing.apple] timestamp = true`)".to_owned());
            }
            _ => {
                return Err("Apple notarization requires a Developer ID signing identity; pass `--sign-identity` or set `NV_SIGN_APPLE_IDENTITY`".to_owned());
            }
        }
    }

    Ok(ResolvedAppleSigning { platform, mode, team_id, provisioning_profile, entitlements_file, notarize })
}

/// Destination path for an embedded provisioning profile inside an Apple `.app` bundle.
pub(crate) fn embedded_provisioning_profile_dest(
    app_bundle: &Path,
    platform: ApplePlatform,
) -> PathBuf {
    match platform {
        ApplePlatform::Macos => app_bundle.join("Contents").join("embedded.provisionprofile"),
        ApplePlatform::IosSim | ApplePlatform::IosDevice | ApplePlatform::Xcframework => {
            app_bundle.join("embedded.mobileprovision")
        }
    }
}

/// Collects nested dylibs, `.framework` bundles, and `.xpc` helpers inside `app_bundle` in
/// deepest-first order so inner code is always signed before the outer `.app`.
pub(crate) fn collect_nested_apple_signables(
    app_bundle: &Path,
    explicit_dylib: Option<&Path>,
) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let search_dirs = [
        app_bundle.join("Contents/Frameworks"),
        app_bundle.join("Contents/PlugIns"),
        app_bundle.join("Contents/XPCServices"),
        app_bundle.join("Frameworks"),
        app_bundle.join("PlugIns"),
    ];

    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
            if p.is_dir() {
                if matches!(ext, "framework" | "xpc" | "appex" | "app") {
                    walk(&p, out);
                    out.push(p);
                } else {
                    walk(&p, out);
                }
            } else if matches!(ext, "dylib" | "so") {
                out.push(p);
            }
        }
    }

    for dir in &search_dirs {
        walk(dir, &mut found);
    }
    if let Some(dylib) = explicit_dylib {
        let already = found.iter().any(|p| p == dylib);
        if !already {
            found.push(dylib.to_path_buf());
        }
    }
    // Sort deepest path components first, then lexicographically for determinism.
    found.sort_by(|a, b| {
        b.components()
            .count()
            .cmp(&a.components().count())
            .then_with(|| a.cmp(b))
    });
    found.dedup();
    found
}

pub(super) fn push_common_codesign_flags(cmd: &mut ResolvedCommand, mode: &ResolvedAppleMode) {
    cmd.args(["--force", "--sign"]);
    match mode {
        ResolvedAppleMode::Adhoc => {
            cmd.arg("-");
        }
        ResolvedAppleMode::Certificate { identity, hardened_runtime, timestamp, keychain } => {
            cmd.arg(identity.as_str());
            if *hardened_runtime {
                cmd.args(["--options", "runtime"]);
            }
            if *timestamp {
                cmd.arg("--timestamp");
            }
            if let Some(kc) = keychain {
                cmd.args(["--keychain", &kc.display().to_string()]);
            }
        }
        ResolvedAppleMode::Disabled => {}
    }
}

/// Builds the ordered `codesign` + verification command sequence for an Apple `.app` bundle.
pub(crate) fn build_apple_codesign_commands(
    config: &ResolvedAppleSigning,
    app_bundle: &Path,
    bundle_id: &str,
    nested_targets: &[PathBuf],
    entitlements_path: Option<&Path>,
) -> Vec<ResolvedCommand> {
    if config.mode == ResolvedAppleMode::Disabled {
        return Vec::new();
    }
    let mut cmds = Vec::with_capacity(nested_targets.len() + 2);
    for nested in nested_targets {
        let mut cmd = ResolvedCommand::new("codesign");
        push_common_codesign_flags(&mut cmd, &config.mode);
        cmd.arg(nested.display().to_string());
        cmds.push(cmd);
    }
    let mut app_cmd = ResolvedCommand::new("codesign");
    push_common_codesign_flags(&mut app_cmd, &config.mode);
    app_cmd.args(["--identifier", bundle_id]);
    if let Some(ent) = entitlements_path {
        app_cmd.args(["--entitlements", &ent.display().to_string()]);
    }
    app_cmd.arg(app_bundle.display().to_string());
    cmds.push(app_cmd);

    let mut verify = ResolvedCommand::new("codesign");
    verify.args(["--verify", "--deep", "--strict", &app_bundle.display().to_string()]);
    cmds.push(verify);
    cmds
}

/// Builds the `ditto` + `xcrun notarytool submit --wait` + optional `xcrun stapler staple` commands.
pub(crate) fn build_apple_notarize_commands(
    notarize: &ResolvedAppleNotarize,
    app_bundle: &Path,
    archive_zip: &Path,
) -> Vec<ResolvedCommand> {
    let mut cmds = Vec::new();
    let mut ditto = ResolvedCommand::new("ditto");
    ditto.args(["-c", "-k", "--keepParent", &app_bundle.display().to_string(), &archive_zip.display().to_string()]);
    cmds.push(ditto);

    let mut submit = ResolvedCommand::new("xcrun");
    submit.args(["notarytool", "submit", &archive_zip.display().to_string()]);
    match &notarize.auth {
        AppleNotarizeAuth::KeychainProfile(profile) => { submit.args(["--keychain-profile", profile]); }
        AppleNotarizeAuth::ApiKey { key_path, key_id, issuer } => {
            submit.args(["--key", &key_path.display().to_string(), "--key-id", key_id, "--issuer", issuer]);
        }
        AppleNotarizeAuth::AppleId { apple_id, team_id, password } => {
            submit.args(["--apple-id", apple_id, "--team-id", team_id, "--password"]);
            submit.secret_arg(password);
        }
    }
    submit.arg("--wait");
    cmds.push(submit);

    if notarize.staple {
        let mut staple = ResolvedCommand::new("xcrun");
        staple.args(["stapler", "staple", &app_bundle.display().to_string()]);
        cmds.push(staple);
        let mut validate = ResolvedCommand::new("xcrun");
        validate.args(["stapler", "validate", &app_bundle.display().to_string()]);
        cmds.push(validate);
    }
    cmds
}

/// Builds `codesign` + `--verify --strict` commands for a macOS `.dmg` when certificate signing is
/// configured (no-op for ad-hoc or disabled signing).
pub(crate) fn build_apple_dmg_codesign_commands(
    config: &ResolvedAppleSigning,
    dmg_path: &Path,
) -> Vec<ResolvedCommand> {
    let ResolvedAppleMode::Certificate { identity, timestamp, keychain, .. } = &config.mode else {
        return Vec::new();
    };
    let mut sign = ResolvedCommand::new("codesign");
    sign.args(["--force", "--sign", identity.as_str()]);
    if *timestamp {
        sign.arg("--timestamp");
    }
    if let Some(kc) = keychain {
        sign.args(["--keychain", &kc.display().to_string()]);
    }
    sign.arg(dmg_path.display().to_string());

    let mut verify = ResolvedCommand::new("codesign");
    verify.args(["--verify", "--strict", &dmg_path.display().to_string()]);
    vec![sign, verify]
}

/// Builds `xcrun notarytool submit --wait` + optional `xcrun stapler staple` commands for a `.dmg`.
pub(crate) fn build_apple_dmg_notarize_commands(
    notarize: &ResolvedAppleNotarize,
    dmg_path: &Path,
) -> Vec<ResolvedCommand> {
    let mut cmds = Vec::new();
    let mut submit = ResolvedCommand::new("xcrun");
    submit.args(["notarytool", "submit", &dmg_path.display().to_string()]);
    match &notarize.auth {
        AppleNotarizeAuth::KeychainProfile(profile) => {
            submit.args(["--keychain-profile", profile]);
        }
        AppleNotarizeAuth::ApiKey { key_path, key_id, issuer } => {
            submit.args([
                "--key",
                &key_path.display().to_string(),
                "--key-id",
                key_id,
                "--issuer",
                issuer,
            ]);
        }
        AppleNotarizeAuth::AppleId { apple_id, team_id, password } => {
            submit.args(["--apple-id", apple_id, "--team-id", team_id, "--password"]);
            submit.secret_arg(password);
        }
    }
    submit.arg("--wait");
    cmds.push(submit);

    if notarize.staple {
        let mut staple = ResolvedCommand::new("xcrun");
        staple.args(["stapler", "staple", &dmg_path.display().to_string()]);
        cmds.push(staple);
        let mut validate = ResolvedCommand::new("xcrun");
        validate.args(["stapler", "validate", &dmg_path.display().to_string()]);
        cmds.push(validate);
    }
    cmds
}

/// Builds deterministic signing-state bytes to mix into the macOS dev bundle cache stamp.
pub(crate) fn apple_signing_stamp_bytes(config: &ResolvedAppleSigning) -> Result<Vec<u8>, String> {
    let mut buf = Vec::with_capacity(128);
    let summary = config.mode_summary();
    buf.extend_from_slice(&(summary.len() as u64).to_le_bytes());
    buf.extend_from_slice(summary.as_bytes());
    if let Some(tid) = &config.team_id {
        buf.push(1);
        buf.extend_from_slice(&(tid.len() as u64).to_le_bytes());
        buf.extend_from_slice(tid.as_bytes());
    } else {
        buf.push(0);
    }
    for opt_path in [&config.provisioning_profile, &config.entitlements_file] {
        if let Some(path) = opt_path {
            buf.push(1);
            let s = path.display().to_string();
            buf.extend_from_slice(&(s.len() as u64).to_le_bytes());
            buf.extend_from_slice(s.as_bytes());
            if let Ok(meta) = fs::metadata(path) {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0u128, |d| d.as_nanos());
                buf.extend_from_slice(&meta.len().to_le_bytes());
                buf.extend_from_slice(&mtime.to_le_bytes());
            }
        } else {
            buf.push(0);
        }
    }
    Ok(buf)
}

/// Embeds optional provisioning profile, lints entitlements, signs an Apple `.app` bundle bottom-up,
/// verifies with `--deep --strict`, and runs optional notarization + stapling.
pub(crate) fn sign_apple_bundle_with_config(
    out_dir: &Path,
    app_bundle: &Path,
    executable: &str,
    bundle_id: &str,
    explicit_dylib: Option<&Path>,
    entitlements_xml: Option<&str>,
    config: &ResolvedAppleSigning,
) -> Result<SigningOutcome, String> {
    if config.mode == ResolvedAppleMode::Disabled {
        return Ok(SigningOutcome {
            mode_label: config.mode_summary(),
            detached_signatures: Vec::new(),
            notes: vec!["Apple signing disabled via configuration".to_owned()],
        });
    }

    let mut notes = Vec::new();
    if let Some(ref profile_src) = config.provisioning_profile {
        if !profile_src.is_file() {
            return Err(format!(
                "Apple provisioning profile not found at '{}'",
                profile_src.display()
            ));
        }
        let dest = embedded_provisioning_profile_dest(app_bundle, config.platform);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
        }
        fs::copy(profile_src, &dest).map_err(|e| {
            format!(
                "failed to embed provisioning profile '{}' -> '{}': {e}",
                profile_src.display(),
                dest.display()
            )
        })?;
        notes.push(format!("profile: {}", dest.display()));
    }

    let mut temp_ent: Option<TempSecretFile> = None;
    let entitlements_path: Option<PathBuf> = if let Some(ref ent_file) = config.entitlements_file {
        if !ent_file.is_file() {
            return Err(format!("Apple entitlements file not found at '{}'", ent_file.display()));
        }
        let mut lint = ResolvedCommand::new("plutil");
        lint.args(["-lint", &ent_file.display().to_string()]);
        run_resolved_command(&lint, &BTreeMap::new())?;
        Some(ent_file.clone())
    } else if let Some(ent_xml) = entitlements_xml {
        let name = format!(".{executable}.entitlements-{}.plist", std::process::id());
        let file = TempSecretFile::create(out_dir, &name, ent_xml.as_bytes())?;
        let mut lint = ResolvedCommand::new("plutil");
        lint.args(["-lint", &file.path().display().to_string()]);
        run_resolved_command(&lint, &BTreeMap::new())?;
        let path = file.path().to_path_buf();
        temp_ent = Some(file);
        Some(path)
    } else {
        None
    };

    if config.platform == ApplePlatform::Macos
        && config.provisioning_profile.is_none()
        && let Some(path) = entitlements_path.as_deref()
    {
        let entitlement = Command::new("/usr/libexec/PlistBuddy")
            .args(["-c", "Print :com.apple.developer.associated-domains"])
            .arg(path)
            .output()
            .map_err(|e| format!("failed to inspect macOS signing entitlements: {e}"))?;
        if entitlement.status.success() {
            return Err(
                "macOS Associated Domains requires a matching provisioning profile. Configure [signing.apple].provisioning_profile, or use [apple].associated_domains for iOS-only Universal Links."
                    .to_owned(),
            );
        }
    }

    let nested = collect_nested_apple_signables(app_bundle, explicit_dylib);
    let cmds = build_apple_codesign_commands(
        config,
        app_bundle,
        bundle_id,
        &nested,
        entitlements_path.as_deref(),
    );
    let empty_env = BTreeMap::new();
    for cmd in &cmds {
        run_resolved_command(cmd, &empty_env)?;
    }
    drop(temp_ent);

    if let Some(ref notarize) = config.notarize {
        let zip_name = format!(".{executable}-notarize-{}.zip", std::process::id());
        let zip_guard = TempSecretFile::create(out_dir, &zip_name, b"")?;
        let zip_path = zip_guard.path().to_path_buf();
        // `ditto` writes the archive fresh; remove placeholder before invoking `ditto`.
        let _ = fs::remove_file(&zip_path);
        println!("==> Submitting {} for Apple notarization...", app_bundle.display());
        let notarize_cmds = build_apple_notarize_commands(notarize, app_bundle, &zip_path);
        for cmd in &notarize_cmds {
            run_resolved_command(cmd, &empty_env)?;
        }
        drop(zip_guard);
        notes.push(if notarize.staple {
            "notarized and stapled".to_owned()
        } else {
            "notarized".to_owned()
        });
    }

    Ok(SigningOutcome {
        mode_label: config.mode_summary(),
        detached_signatures: Vec::new(),
        notes,
    })
}

/// Signs an `.xcframework` bundle when certificate signing is configured (no-op for ad-hoc/disabled).
pub(crate) fn sign_apple_xcframework(
    xcframework: &Path,
    config: &ResolvedAppleSigning,
) -> Result<Option<String>, String> {
    let ResolvedAppleMode::Certificate { identity, timestamp, keychain, .. } = &config.mode else {
        return Ok(None);
    };
    let mut cmd = ResolvedCommand::new("codesign");
    cmd.args(["--force", "--sign", identity.as_str()]);
    if *timestamp {
        cmd.arg("--timestamp");
    }
    if let Some(kc) = keychain {
        cmd.args(["--keychain", &kc.display().to_string()]);
    }
    cmd.arg(xcframework.display().to_string());
    run_resolved_command(&cmd, &BTreeMap::new())?;

    let mut verify = ResolvedCommand::new("codesign");
    verify.args(["--verify", "--strict", &xcframework.display().to_string()]);
    run_resolved_command(&verify, &BTreeMap::new())?;
    Ok(Some(format!("signed xcframework ({identity})")))
}
