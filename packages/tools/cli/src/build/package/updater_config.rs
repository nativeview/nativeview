//! Public `nv_updater_config.json` generator and multi-target resource stager.
//!
//! Serializes only public updater configuration from `NvManifest` (`[app]`, `[apple]`,
//! `[package.windows]`, `[updater]`, `[updater.ota]`, and `[android.updater]`) plus linked
//! `host_modules` matching `nativeview_updater::config::UpdaterRuntimeConfig`. Strictly refuses
//! any private key material or secret environment variable names.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use nativeview_cli::manifest::{ManifestAppInfo, NvManifest};
use nativeview_cli::release::{expand_layout_template, LayoutVars};
use nativeview_hash::sha256_hex;
pub(crate) use nativeview_updater::native::{
    InstallRootDescriptor, InstallRootTargetKind, INSTALL_ROOT_MARKER_FILENAME,
};
use serde::{Deserialize, Serialize};

/// Canonical embedded updater configuration filename read by `UpdaterRuntimeConfig::discover()`.
pub(crate) const UPDATER_CONFIG_FILENAME: &str = "nv_updater_config.json";
/// Environment variable overriding the embedded `native_sequence` when unset in `nativeview.toml`.
pub(crate) const NATIVE_SEQUENCE_ENV: &str = "NV_NATIVE_SEQUENCE";

/// Sparkle 2 feed configuration inside `nv_updater_config.json`, matching
/// `nativeview_updater::config::SparkleRuntimeConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EmbeddedSparkleConfig {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub appcast_url: Option<String>,
}

/// Public embedded runtime configuration matching
/// `nativeview_updater::config::UpdaterRuntimeConfig` (zero private keys/secrets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EmbeddedUpdaterConfig {
    pub enabled: bool,
    pub app_id: String,
    pub native_version: String,
    pub native_sequence: u64,
    pub channel: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ota_channel: Option<String>,
    pub endpoints: Vec<String>,
    pub ota_endpoints: Vec<String>,
    pub pubkeys: BTreeMap<String, String>,
    pub delta: bool,
    pub sparkle: EmbeddedSparkleConfig,
    pub auto_check: bool,
    #[serde(default)]
    pub host_modules: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_store_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub msix_appinstaller_uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android_distribution: Option<String>,
}

/// Returns `true` when `manifest` enables the updater or configures any public updater endpoints,
/// keys, OTA endpoints, or Sparkle feed URL.
#[must_use]
pub(crate) fn should_embed_updater_config(manifest: &NvManifest) -> bool {
    manifest.updater.enabled
        || manifest.updater.pubkey.is_some()
        || !manifest.updater.pubkeys.is_empty()
        || manifest.updater.pubkey_env.is_some()
        || !manifest.updater.endpoints.is_empty()
        || manifest.updater.ota.enabled
        || !manifest.updater.ota.endpoints.is_empty()
        || (manifest.updater.sparkle && manifest.updater.sparkle_feed_url.is_some())
}

fn derive_pubkey_fingerprint_id(pubkey_b64: &str) -> Result<String, String> {
    let trimmed = pubkey_b64.trim();
    if trimmed.contains("PRIVATE KEY") {
        return Err(
            "refusing to embed private key material inside nv_updater_config.json".to_owned(),
        );
    }
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|e| format!("invalid base64 Ed25519 public key in updater config: {e}"))?;
    if decoded.len() != 32 {
        return Err(format!(
            "Ed25519 public key in updater config must decode to 32 raw bytes (got {})",
            decoded.len()
        ));
    }
    Ok(sha256_hex(&decoded)[..16].to_owned())
}

fn expand_endpoint(
    raw: &str,
    channel: &str,
    version: &str,
    target: Option<&str>,
    arch: Option<&str>,
) -> Result<String, String> {
    if !raw.contains("{{") {
        return Ok(raw.trim().to_owned());
    }
    expand_layout_template(raw.trim(), &LayoutVars { channel, version, target, arch })
}

/// Builds a strictly public [`EmbeddedUpdaterConfig`] from `manifest`, `info`, and linked
/// `host_modules`.
///
/// Expands `{{channel}}`, `{{version}}`, `{{target}}`, and `{{arch}}` placeholders in endpoint
/// templates using `ReleasePublicationLayout`'s shared template expander and strictly omits any
/// private key env vars or secret material.
pub(crate) fn build_embedded_updater_config(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    target: Option<&str>,
    arch: Option<&str>,
    host_modules: &[String],
) -> Result<EmbeddedUpdaterConfig, String> {
    let channel = manifest.updater.channel.clone();
    let version = info.package_version.clone();
    let app_id = if target == Some("android") {
        manifest.resolved_android_id(info).map_err(|e| e.to_string())?
    } else {
        manifest.resolved_id(info)
    };

    let mut pubkeys = BTreeMap::new();
    for (key_id, b64) in &manifest.updater.pubkeys {
        let _ = derive_pubkey_fingerprint_id(b64)?;
        pubkeys.insert(key_id.clone(), b64.trim().to_owned());
    }
    if let Some(ref single) = manifest.updater.pubkey {
        let fp = derive_pubkey_fingerprint_id(single)?;
        let clean = single.trim().to_owned();
        if !pubkeys.values().any(|v| v == &clean) {
            pubkeys.entry(fp).or_insert(clean);
        }
    }
    if let Some(ref env_var) = manifest.updater.pubkey_env
        && let Ok(val) = env::var(env_var)
        && !val.trim().is_empty()
    {
        let fp = derive_pubkey_fingerprint_id(&val)?;
        let clean = val.trim().to_owned();
        if !pubkeys.values().any(|v| v == &clean) {
            pubkeys.entry(fp).or_insert(clean);
        }
    }

    let mut endpoints = Vec::with_capacity(manifest.updater.endpoints.len());
    for raw in &manifest.updater.endpoints {
        endpoints.push(expand_endpoint(raw, &channel, &version, target, arch)?);
    }

    let ota_channel_opt = manifest.updater.ota.channel.clone();
    let effective_ota_channel = ota_channel_opt.as_deref().unwrap_or(&channel);
    let mut ota_endpoints = Vec::with_capacity(manifest.updater.ota.endpoints.len());
    if manifest.updater.ota.enabled || !manifest.updater.ota.endpoints.is_empty() {
        for raw in &manifest.updater.ota.endpoints {
            ota_endpoints.push(expand_endpoint(raw, effective_ota_channel, &version, target, arch)?);
        }
    }

    let appcast_url = manifest
        .updater
        .sparkle_feed_url
        .as_deref()
        .map(|raw| expand_endpoint(raw, &channel, &version, target, arch))
        .transpose()?;

    let norm_modules: Vec<String> = host_modules
        .iter()
        .map(|m| m.trim().to_owned())
        .filter(|m| !m.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let app_store_id = manifest.apple.app_store_id.clone();
    let msix_appinstaller_uri = manifest
        .package
        .windows
        .appinstaller_uri
        .as_deref()
        .map(|raw| expand_endpoint(raw, &channel, &version, target, arch))
        .transpose()?;

    let android_distribution = (target == Some("android"))
        .then(|| manifest.android.updater.distribution.as_str().to_owned());

    let native_sequence = resolve_native_sequence(manifest)?;

    Ok(EmbeddedUpdaterConfig {
        enabled: manifest.updater.enabled,
        app_id,
        native_version: version,
        native_sequence,
        channel,
        ota_channel: ota_channel_opt,
        endpoints,
        ota_endpoints,
        pubkeys,
        delta: manifest.updater.delta,
        sparkle: EmbeddedSparkleConfig {
            enabled: manifest.updater.sparkle,
            appcast_url,
        },
        auto_check: true,
        host_modules: norm_modules,
        app_store_id,
        msix_appinstaller_uri,
        android_distribution,
    })
}

/// Serializes `nv_updater_config.json` bytes when [`should_embed_updater_config`] is `true`.
pub(crate) fn render_updater_config_json_if_needed(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    target: Option<&str>,
    arch: Option<&str>,
    host_modules: &[String],
) -> Result<Option<Vec<u8>>, String> {
    if !should_embed_updater_config(manifest) {
        return Ok(None);
    }
    let cfg = build_embedded_updater_config(manifest, info, target, arch, host_modules)?;
    let mut json = serde_json::to_string_pretty(&cfg)
        .map_err(|e| format!("failed to serialize {UPDATER_CONFIG_FILENAME}: {e}"))?;
    json.push('\n');
    if json.contains("PRIVATE KEY") || json.contains("private_key") {
        return Err(format!(
            "internal safety check failed: {UPDATER_CONFIG_FILENAME} must never contain private keys"
        ));
    }
    Ok(Some(json.into_bytes()))
}

/// Writes `<dest_dir>/nv_updater_config.json` when updater configuration is active, or removes
/// any stale embedded config file when updater configuration is absent.
pub(crate) fn stage_updater_config_if_needed(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    target: Option<&str>,
    arch: Option<&str>,
    host_modules: &[String],
    dest_dir: &Path,
) -> Result<Option<PathBuf>, String> {
    let dest = dest_dir.join(UPDATER_CONFIG_FILENAME);
    let Some(bytes) = render_updater_config_json_if_needed(manifest, info, target, arch, host_modules)?
    else {
        if dest.is_file() {
            let _ = fs::remove_file(&dest);
        }
        return Ok(None);
    };
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("failed to create '{}': {e}", dest_dir.display()))?;
    let tmp = dest_dir.join(format!(".{UPDATER_CONFIG_FILENAME}.tmp"));
    fs::write(&tmp, &bytes)
        .map_err(|e| format!("failed to write '{}': {e}", tmp.display()))?;
    fs::rename(&tmp, &dest)
        .map_err(|e| format!("failed to publish '{}': {e}", dest.display()))?;
    Ok(Some(dest))
}

/// Applies an optional CLI `--sequence <N>` override onto `manifest.updater.native_sequence`.
pub(crate) fn apply_sequence_override(
    manifest: &mut NvManifest,
    sequence: Option<u64>,
) -> Result<(), String> {
    if let Some(seq) = sequence {
        if seq == 0 {
            return Err("`--sequence` must be >= 1".to_owned());
        }
        manifest.updater.native_sequence = Some(seq);
    }
    Ok(())
}

fn resolve_native_sequence(manifest: &NvManifest) -> Result<u64, String> {
    if let Some(seq) = manifest.updater.native_sequence {
        if seq == 0 {
            return Err("updater.native_sequence must be >= 1".to_owned());
        }
        return Ok(seq);
    }
    if let Ok(raw) = env::var(NATIVE_SEQUENCE_ENV) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let parsed = trimmed.parse::<u64>().map_err(|e| {
                format!("invalid {NATIVE_SEQUENCE_ENV} '{trimmed}' (expected integer >= 1): {e}")
            })?;
            if parsed == 0 {
                return Err(format!("{NATIVE_SEQUENCE_ENV} must be >= 1"));
            }
            return Ok(parsed);
        }
    }
    Ok(1)
}

/// Writes the canonical typed `.nv-install-root` descriptor from `nativeview_updater::native`
/// inside a packaged directory install root (Linux `.tar.zst` / Windows portable `.zip`) so
/// `DesktopSwapper` verifies ownership and launches the exact executable.
pub(crate) fn write_install_root_marker(
    stage_dir: &Path,
    descriptor: &InstallRootDescriptor,
) -> Result<PathBuf, String> {
    descriptor.validate().map_err(|e| e.to_string())?;
    fs::create_dir_all(stage_dir)
        .map_err(|e| format!("failed to create '{}': {e}", stage_dir.display()))?;
    let dest = stage_dir.join(INSTALL_ROOT_MARKER_FILENAME);
    let mut json = descriptor.to_json();
    json.push('\n');
    fs::write(&dest, json.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", dest.display()))?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_config_matches_updater_runtime_config_and_omits_secrets() {
        let toml = r#"
[app]
name = "Acme Studio"
id = "com.acme.studio"
executable = "acme-studio"

[apple]
app_store_id = "6846677578"

[package.windows]
appinstaller_uri = "https://updates.acme.invalid/{{channel}}/AcmeStudio.appinstaller"

[updater]
enabled = true
channel = "beta"
delta = true
endpoints = ["https://updates.acme.invalid/{{channel}}/latest.json"]
private_key_env = "NV_RELEASE_SIGNING_KEY"
private_key_password_env = "NV_RELEASE_SIGNING_PASS"
sparkle = true
sparkle_feed_url = "https://updates.acme.invalid/{{channel}}/appcast.xml"

[updater.pubkeys]
key-2026 = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="

[updater.ota]
enabled = true
channel = "ota-canary"
endpoints = ["https://updates.acme.invalid/ota/{{channel}}/{{target}}/{{arch}}/ota-manifest.json"]

[android.updater]
distribution = "play"
"#;
        let manifest = NvManifest::parse_toml(toml).expect("parse manifest");
        let info = ManifestAppInfo::new("acme-studio", "1.2.3", "acme_studio");
        let modules = vec!["updater".to_owned(), "camera".to_owned(), "updater".to_owned()];
        let raw = render_updater_config_json_if_needed(
            &manifest,
            &info,
            Some("macos"),
            Some("arm64"),
            &modules,
        )
        .expect("render config")
        .expect("config should be emitted");
        let text = String::from_utf8(raw.clone()).expect("utf-8 json");
        assert!(!text.contains("PRIVATE KEY"));
        assert!(!text.contains("private_key"));
        assert!(!text.contains("NV_RELEASE_SIGNING_KEY"));

        let embedded: EmbeddedUpdaterConfig =
            serde_json::from_slice(&raw).expect("parse EmbeddedUpdaterConfig");
        assert_eq!(embedded.native_sequence, 1);
        assert_eq!(embedded.ota_channel.as_deref(), Some("ota-canary"));
        assert_eq!(embedded.host_modules, vec!["camera", "updater"]);
        assert_eq!(embedded.app_store_id.as_deref(), Some("6846677578"));
        assert_eq!(
            embedded.msix_appinstaller_uri.as_deref(),
            Some("https://updates.acme.invalid/beta/AcmeStudio.appinstaller")
        );

        // Verify compatibility with `nativeview_updater::config::UpdaterRuntimeConfig`.
        let parsed = nativeview_updater::config::UpdaterRuntimeConfig::from_json_bytes(&raw)
            .expect("UpdaterRuntimeConfig parses embedded json");
        parsed.validate().expect("embedded config validates cleanly");
        assert!(parsed.enabled);
        assert_eq!(parsed.app_id, "com.acme.studio");
        assert_eq!(parsed.native_version, "1.2.3");
        assert_eq!(parsed.native_sequence, 1);
        assert_eq!(parsed.channel, "beta");

        // Explicit `[updater].native_sequence` propagates cleanly into embedded config.
        let mut seq_manifest = manifest.clone();
        seq_manifest.updater.native_sequence = Some(42);
        let seq_raw = render_updater_config_json_if_needed(
            &seq_manifest,
            &info,
            Some("linux"),
            Some("x86_64"),
            &modules,
        )
        .unwrap()
        .unwrap();
        let seq_parsed = nativeview_updater::config::UpdaterRuntimeConfig::from_json_bytes(&seq_raw)
            .expect("parse explicit native_sequence");
        assert_eq!(seq_parsed.native_sequence, 42);
        assert_eq!(parsed.endpoints, vec!["https://updates.acme.invalid/beta/latest.json"]);
        assert_eq!(
            parsed.ota_endpoints,
            vec!["https://updates.acme.invalid/ota/ota-canary/macos/arm64/ota-manifest.json"]
        );
        assert_eq!(parsed.pubkeys.len(), 1);
        assert_eq!(parsed.pubkeys[0].key_id, "key-2026");
        assert!(parsed.delta);
        assert!(parsed.auto_check);
        assert!(parsed.sparkle.enabled);
        assert_eq!(
            parsed.sparkle.appcast_url.as_deref(),
            Some("https://updates.acme.invalid/beta/appcast.xml")
        );

        // Android target includes `[android.updater].distribution`.
        let android_cfg = build_embedded_updater_config(
            &manifest,
            &info,
            Some("android"),
            Some("arm64-v8a"),
            &modules,
        )
        .expect("android embedded config");
        assert_eq!(android_cfg.android_distribution.as_deref(), Some("play"));

        // Disabled manifest without keys or endpoints emits nothing.
        let bare = NvManifest::parse_toml("[app]\nname = \"Bare\"\n").unwrap();
        assert!(!should_embed_updater_config(&bare));
        assert!(render_updater_config_json_if_needed(
            &bare,
            &info,
            Some("linux"),
            Some("x86_64"),
            &[],
        )
        .unwrap()
        .is_none());
    }

    #[test]
    fn install_root_marker_emits_typed_linux_and_windows_descriptors() {
        let tmp = tempfile::tempdir().unwrap();
        let lin_dir = tmp.path().join("linux");
        let lin_input = InstallRootDescriptor::new(
            "com.acme.studio".to_owned(),
            "2.0.0".to_owned(),
            "acme-studio".to_owned(),
            Some("usr/lib".to_owned()),
            InstallRootTargetKind::LinuxInstallDir,
        )
        .unwrap();
        let lin_path = write_install_root_marker(&lin_dir, &lin_input).unwrap();
        let lin_desc =
            InstallRootDescriptor::from_json_bytes(&fs::read(&lin_path).unwrap()).unwrap();
        assert_eq!(lin_desc.schema_version, nativeview_updater::native::INSTALL_ROOT_SCHEMA_VERSION);
        assert_eq!(lin_desc.app_id, "com.acme.studio");
        assert_eq!(lin_desc.version, "2.0.0");
        assert_eq!(lin_desc.executable, "acme-studio");
        assert_eq!(lin_desc.lib_dir.as_deref(), Some("usr/lib"));
        assert_eq!(lin_desc.target_kind, InstallRootTargetKind::LinuxInstallDir);

        let win_dir = tmp.path().join("windows");
        let win_input = InstallRootDescriptor::new(
            "com.acme.studio".to_owned(),
            "2.0.0".to_owned(),
            "acme-studio.exe".to_owned(),
            None,
            InstallRootTargetKind::WindowsStagedDir,
        )
        .unwrap();
        let win_path = write_install_root_marker(&win_dir, &win_input).unwrap();
        let win_raw = fs::read_to_string(&win_path).unwrap();
        assert!(!win_raw.contains("\"lib_dir\""), "{win_raw}");
        let win_desc = InstallRootDescriptor::from_json_bytes(win_raw.as_bytes()).unwrap();
        assert_eq!(win_desc.executable, "acme-studio.exe");
        assert_eq!(win_desc.lib_dir, None);
        assert_eq!(win_desc.target_kind, InstallRootTargetKind::WindowsStagedDir);

        // Traversal executable paths are rejected by the canonical updater constructor.
        assert!(InstallRootDescriptor::new(
            "com.acme.studio".to_owned(),
            "2.0.0".to_owned(),
            "../escape".to_owned(),
            None,
            InstallRootTargetKind::LinuxInstallDir,
        )
        .is_err());
    }
}
