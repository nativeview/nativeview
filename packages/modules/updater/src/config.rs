//! Production runtime configuration (`nv_updater_config.json`) discovery, parsing, validation,
//! and OS-standard data directory resolution.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_codec::json::{JsonLimits, JsonScanner, JsonValueKind};

use crate::crypto::{TrustedPublicKey, validate_update_url};
use crate::error::UpdaterError;
use crate::policy::MAX_MANIFEST_BYTES;

pub use crate::factory::{
    build_production_engine, build_production_engine_from_config,
    build_production_engine_from_config_with_fetcher, build_production_engine_or_failed,
    default_native_build_fingerprint, generate_random_uuid_v4, load_or_create_install_id,
    production_host_abi_info,
};

/// Filename searched for embedded updater runtime configuration.
pub const UPDATER_CONFIG_FILENAME: &str = "nv_updater_config.json";
/// Environment variable overriding the `nv_updater_config.json` path.
pub const UPDATER_CONFIG_PATH_ENV: &str = "NV_UPDATER_CONFIG_PATH";

/// Optional Sparkle 2 appcast configuration inside `nv_updater_config.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SparkleRuntimeConfig {
    /// Whether Sparkle 2 appcast checking is enabled.
    pub enabled: bool,
    /// Optional Sparkle 2 `appcast.xml` endpoint URL.
    pub appcast_url: Option<String>,
}

/// Embedded production configuration loaded from `nv_updater_config.json` or built explicitly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdaterRuntimeConfig {
    /// Whether updates are enabled (`true` by default when config is present).
    pub enabled: bool,
    /// Reverse-DNS application identifier (e.g. `"com.acme.studio"`).
    pub app_id: String,
    /// Installed native host semantic version (e.g. `"1.0.0"`).
    pub native_version: String,
    /// Optional installed native sequence floor (defaults to `0`).
    pub native_sequence: u64,
    /// Optional installed native artifact SHA-256 hex digest.
    pub native_artifact_sha256: Option<String>,
    /// Optional explicit native build fingerprint (defaults to running executable fingerprint).
    pub native_build_fingerprint: Option<String>,
    /// Release channel (defaults to `"stable"`).
    pub channel: String,
    /// Signed native manifest endpoints (`latest.json`).
    pub endpoints: Vec<String>,
    /// Signed OTA manifest endpoints (`ota-manifest.json`).
    pub ota_endpoints: Vec<String>,
    /// Trusted Ed25519 public keys (`key_id -> base64` 32-byte pubkey).
    pub pubkeys: Vec<TrustedPublicKey>,
    /// Optional explicit updater data directory (defaults to OS-standard app data dir).
    pub data_dir: Option<PathBuf>,
    /// Whether `.nvdelta` binary delta patching is enabled (default `true`).
    pub delta: bool,
    /// Optional Sparkle 2 appcast configuration.
    pub sparkle: SparkleRuntimeConfig,
    /// Whether automatic update checks are enabled on startup (default `true`).
    pub auto_check: bool,
    /// Native modules linked into the host binary (used for OTA `required_modules` checks).
    pub installed_modules: Vec<String>,
    /// Optional live native install target path for [`DesktopSwapApplier`](crate::native::DesktopSwapApplier).
    pub target_path: Option<PathBuf>,
}

impl Default for UpdaterRuntimeConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            app_id: String::new(),
            native_version: "0.0.0".to_owned(),
            native_sequence: 0,
            native_artifact_sha256: None,
            native_build_fingerprint: None,
            channel: "stable".to_owned(),
            endpoints: Vec::new(),
            ota_endpoints: Vec::new(),
            pubkeys: Vec::new(),
            data_dir: None,
            delta: true,
            sparkle: SparkleRuntimeConfig::default(),
            auto_check: true,
            installed_modules: vec!["updater".to_owned()],
            target_path: None,
        }
    }
}

impl UpdaterRuntimeConfig {
    /// Discovers `nv_updater_config.json` in priority order:
    /// 1. `NV_UPDATER_CONFIG_PATH` environment variable (fails with `InvalidConfig` if set & unreadable/invalid)
    /// 2. `<exe_dir>/nv_updater_config.json`
    /// 3. macOS app bundle `<bundle>.app/Contents/Resources/nv_updater_config.json`
    pub fn discover() -> Result<Option<Self>, UpdaterError> {
        if let Ok(env_path) = std::env::var(UPDATER_CONFIG_PATH_ENV) {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                return Self::from_file(Path::new(trimmed)).map(Some);
            }
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let candidate = dir.join(UPDATER_CONFIG_FILENAME);
                if candidate.is_file() {
                    return Self::from_file(&candidate).map(Some);
                }
            }
            if let Some(resources_cfg) = find_macos_bundle_resources_config(&exe)
                && resources_cfg.is_file()
            {
                return Self::from_file(&resources_cfg).map(Some);
            }
        }
        Ok(None)
    }

    /// Reads and parses `nv_updater_config.json` from `path`.
    pub fn from_file(path: &Path) -> Result<Self, UpdaterError> {
        let raw = fs::read(path).map_err(|e| {
            UpdaterError::InvalidConfig(format!(
                "failed to read updater config `{}`: {e}",
                path.display()
            ))
        })?;
        Self::from_json_bytes(&raw)
    }

    /// Parses an `nv_updater_config.json` document using `JsonScanner` (zero `serde_json`).
    pub fn from_json_bytes(raw: &[u8]) -> Result<Self, UpdaterError> {
        if raw.len() > MAX_MANIFEST_BYTES as usize {
            return Err(UpdaterError::PayloadTooLarge {
                actual: raw.len() as u64,
                max: u64::from(MAX_MANIFEST_BYTES),
            });
        }
        let limits = JsonLimits {
            max_depth: 12,
            max_bytes: MAX_MANIFEST_BYTES as usize,
            max_members: 2048,
        };
        let mut s = JsonScanner::from_bytes(raw, limits).map_err(|e| {
            UpdaterError::InvalidConfig(format!("invalid updater config JSON: {e}"))
        })?;
        s.begin_object().map_err(|e| {
            UpdaterError::InvalidConfig(format!("updater config must be a JSON object: {e}"))
        })?;

        let mut cfg = Self::default();
        while let Some(key) = s.next_key().map_err(config_json_err)? {
            match &*key {
                "enabled" => cfg.enabled = s.parse_bool().map_err(config_json_err)?,
                "app_id" => cfg.app_id = s.parse_str().map_err(config_json_err)?.into_owned(),
                "native_version" => {
                    cfg.native_version = s.parse_str().map_err(config_json_err)?.into_owned();
                }
                "native_sequence" => cfg.native_sequence = s.parse_u64().map_err(config_json_err)?,
                "native_artifact_sha256" => {
                    cfg.native_artifact_sha256 = parse_opt_str(&mut s)?;
                }
                "native_build_fingerprint" => {
                    cfg.native_build_fingerprint = parse_opt_str(&mut s)?;
                }
                "channel" => {
                    if let Some(ch) = parse_opt_str(&mut s)? {
                        cfg.channel = ch;
                    }
                }
                "endpoints" => cfg.endpoints = parse_str_array(&mut s)?,
                "ota_endpoints" => cfg.ota_endpoints = parse_str_array(&mut s)?,
                "pubkeys" => {
                    s.begin_object().map_err(config_json_err)?;
                    while let Some(key_id) = s.next_key().map_err(config_json_err)? {
                        let b64 = s.parse_str().map_err(config_json_err)?;
                        let pk = TrustedPublicKey::from_base64(key_id.into_owned(), &b64)
                            .map_err(|e| UpdaterError::InvalidConfig(e.to_string()))?;
                        cfg.pubkeys.push(pk);
                    }
                }
                "data_dir" => {
                    cfg.data_dir = parse_opt_str(&mut s)?.map(PathBuf::from);
                }
                "delta" => cfg.delta = s.parse_bool().map_err(config_json_err)?,
                "auto_check" => cfg.auto_check = s.parse_bool().map_err(config_json_err)?,
                "sparkle" => cfg.sparkle = parse_sparkle_config(&mut s)?,
                "installed_modules" => cfg.installed_modules = parse_str_array(&mut s)?,
                "target_path" => {
                    cfg.target_path = parse_opt_str(&mut s)?.map(PathBuf::from);
                }
                _ => s.skip_value().map_err(config_json_err)?,
            }
        }
        s.finish().map_err(config_json_err)?;
        Ok(cfg)
    }

    /// Validates configuration invariants.
    ///
    /// When `enabled == true`, fails loudly with [`UpdaterError::InvalidConfig`] if `endpoints`
    /// (across native/OTA/Sparkle) or `pubkeys` are empty, or if any configured URL fails
    /// [`validate_update_url`].
    pub fn validate(&self) -> Result<(), UpdaterError> {
        if self.app_id.trim().is_empty() {
            return Err(UpdaterError::InvalidConfig(
                "updater config missing non-empty `app_id`".into(),
            ));
        }
        validate_safe_app_id(&self.app_id)?;
        if !self.enabled {
            return Ok(());
        }
        let has_sparkle = self.sparkle.enabled && self.sparkle.appcast_url.is_some();
        if self.endpoints.is_empty() && self.ota_endpoints.is_empty() && !has_sparkle {
            return Err(UpdaterError::InvalidConfig(
                "updater is enabled but no `endpoints`, `ota_endpoints`, or Sparkle appcast URL configured"
                    .into(),
            ));
        }
        if self.pubkeys.is_empty() {
            return Err(UpdaterError::InvalidConfig(
                "updater is enabled but `pubkeys` is empty (refusing unsigned updates)".into(),
            ));
        }
        for url in &self.endpoints {
            validate_update_url("config.endpoints", url)
                .map_err(|e| UpdaterError::InvalidConfig(e.to_string()))?;
        }
        for url in &self.ota_endpoints {
            validate_update_url("config.ota_endpoints", url)
                .map_err(|e| UpdaterError::InvalidConfig(e.to_string()))?;
        }
        if let Some(ref appcast) = self.sparkle.appcast_url {
            validate_update_url("config.sparkle.appcast_url", appcast)
                .map_err(|e| UpdaterError::InvalidConfig(e.to_string()))?;
        }
        Ok(())
    }

    /// Resolves the updater data directory, defaulting to the OS-standard per-app data location:
    /// - macOS: `~/Library/Application Support/<app_id>/nv_updater`
    /// - Linux: `$XDG_DATA_HOME/<app_id>/nv_updater` (fallback `$HOME/.local/share/<app_id>/nv_updater`)
    /// - Windows: `%LOCALAPPDATA%\<app_id>\nv_updater`
    pub fn resolved_data_dir(&self) -> Result<PathBuf, UpdaterError> {
        if let Some(ref explicit) = self.data_dir {
            return Ok(explicit.clone());
        }
        validate_safe_app_id(&self.app_id)?;
        default_os_data_dir(&self.app_id)
    }
}

/// Resolves the OS-standard updater data directory for `app_id`.
pub fn default_os_data_dir(app_id: &str) -> Result<PathBuf, UpdaterError> {
    validate_safe_app_id(app_id)?;
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").map_err(|_| {
            UpdaterError::InvalidConfig("HOME environment variable unset on macOS".into())
        })?;
        Ok(PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join(app_id)
            .join("nv_updater"))
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("LOCALAPPDATA").map_err(|_| {
            UpdaterError::InvalidConfig("LOCALAPPDATA environment variable unset on Windows".into())
        })?;
        Ok(PathBuf::from(base).join(app_id).join("nv_updater"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            return Ok(PathBuf::from(xdg).join(app_id).join("nv_updater"));
        }
        let home = std::env::var("HOME").map_err(|_| {
            UpdaterError::InvalidConfig(
                "neither XDG_DATA_HOME nor HOME is set to resolve updater data_dir".into(),
            )
        })?;
        Ok(PathBuf::from(home)
            .join(".local")
            .join("share")
            .join(app_id)
            .join("nv_updater"))
    }
}

fn find_macos_bundle_resources_config(exe_path: &Path) -> Option<PathBuf> {
    let mut cur = exe_path.parent();
    while let Some(dir) = cur {
        if dir.file_name().and_then(|n| n.to_str()) == Some("Contents")
            && dir
                .parent()
                .and_then(|p| p.extension())
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        {
            return Some(dir.join("Resources").join(UPDATER_CONFIG_FILENAME));
        }
        cur = dir.parent();
    }
    None
}

fn validate_safe_app_id(app_id: &str) -> Result<(), UpdaterError> {
    if app_id.is_empty()
        || app_id.contains('/')
        || app_id.contains('\\')
        || app_id.contains("..")
        || app_id.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(UpdaterError::InvalidConfig(format!(
            "unsafe updater app_id `{app_id}`"
        )));
    }
    Ok(())
}

fn config_json_err(err: nativeview_codec::json::JsonError) -> UpdaterError {
    UpdaterError::InvalidConfig(format!("updater config JSON error: {err}"))
}

fn parse_opt_str(s: &mut JsonScanner<'_>) -> Result<Option<String>, UpdaterError> {
    if s.peek_kind().map_err(config_json_err)? == JsonValueKind::Null {
        s.parse_null().map_err(config_json_err)?;
        Ok(None)
    } else {
        Ok(Some(s.parse_str().map_err(config_json_err)?.into_owned()))
    }
}

fn parse_str_array(s: &mut JsonScanner<'_>) -> Result<Vec<String>, UpdaterError> {
    let mut out = Vec::new();
    s.begin_array().map_err(config_json_err)?;
    while s.next_element().map_err(config_json_err)? {
        out.push(s.parse_str().map_err(config_json_err)?.into_owned());
    }
    Ok(out)
}

fn parse_sparkle_config(s: &mut JsonScanner<'_>) -> Result<SparkleRuntimeConfig, UpdaterError> {
    match s.peek_kind().map_err(config_json_err)? {
        JsonValueKind::Null => {
            s.parse_null().map_err(config_json_err)?;
            Ok(SparkleRuntimeConfig::default())
        }
        JsonValueKind::Bool => {
            let enabled = s.parse_bool().map_err(config_json_err)?;
            Ok(SparkleRuntimeConfig {
                enabled,
                appcast_url: None,
            })
        }
        JsonValueKind::String => {
            let url = s.parse_str().map_err(config_json_err)?.into_owned();
            Ok(SparkleRuntimeConfig {
                enabled: !url.is_empty(),
                appcast_url: (!url.is_empty()).then_some(url),
            })
        }
        JsonValueKind::Object => {
            s.begin_object().map_err(config_json_err)?;
            let mut cfg = SparkleRuntimeConfig {
                enabled: true,
                appcast_url: None,
            };
            while let Some(k) = s.next_key().map_err(config_json_err)? {
                match &*k {
                    "enabled" => cfg.enabled = s.parse_bool().map_err(config_json_err)?,
                    "appcast_url" | "url" => cfg.appcast_url = parse_opt_str(s)?,
                    _ => s.skip_value().map_err(config_json_err)?,
                }
            }
            Ok(cfg)
        }
        _ => Err(UpdaterError::InvalidConfig(
            "updater config `sparkle` must be bool, string URL, null, or object".into(),
        )),
    }
}
