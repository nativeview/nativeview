//! Production runtime configuration (`nv_updater_config.json`) discovery, parsing, validation,
//! and OS-standard data directory resolution.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use nativeview_abi::{NvHostStatus, NvModStatus};
use nativeview_codec::json::{JsonLimits, JsonScanner, JsonValueKind};

use crate::crypto::{TrustedPublicKey, validate_update_url};
use crate::error::UpdaterError;
use crate::policy::MAX_MANIFEST_BYTES;

pub use crate::factory::{
    build_production_engine, build_production_engine_from_config,
    build_production_engine_from_config_with_fetcher, build_production_engine_or_failed,
    default_native_build_fingerprint, generate_random_uuid_v4, load_or_create_install_id,
    production_host_abi_info, resolve_installed_target,
};

static EMBEDDED_CONFIG_JSON: Mutex<Option<Vec<u8>>> = Mutex::new(None);
static RUNTIME_APP_STORE_ID: Mutex<Option<String>> = Mutex::new(None);
static RUNTIME_MSIX_URI: Mutex<Option<String>> = Mutex::new(None);

/// Canonical OTA slot identity scope shared identically between `factory.rs` and
/// `nv_updater_boot_resolve_from_config` so boot resolution and runtime staging never diverge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalOtaScope {
    /// Resolved OS data directory (`.../nv_updater`).
    pub data_dir: PathBuf,
    /// Reverse-DNS application identifier.
    pub app_id: String,
    /// Effective OTA release channel (`ota_channel` if set, else `channel`).
    pub ota_channel: String,
    /// Installed native host semantic version.
    pub native_version: String,
    /// Installed native host monotonic sequence floor.
    pub native_sequence: u64,
    /// Optional installed native artifact SHA-256 hex digest.
    pub native_artifact_sha256: Option<String>,
    /// Canonical executable fingerprint computed once in Rust.
    pub native_fingerprint: String,
}

/// Computes the canonical OTA scope ONCE in Rust from `cfg`.
pub fn resolve_canonical_ota_scope(
    cfg: &UpdaterRuntimeConfig,
) -> Result<CanonicalOtaScope, UpdaterError> {
    let data_dir = cfg.resolved_data_dir()?;
    let native_fingerprint = cfg
        .native_build_fingerprint
        .clone()
        .unwrap_or_else(default_native_build_fingerprint);
    Ok(CanonicalOtaScope {
        data_dir,
        app_id: cfg.app_id.clone(),
        ota_channel: cfg.effective_ota_channel().to_owned(),
        native_version: cfg.native_version.clone(),
        native_sequence: cfg.native_sequence,
        native_artifact_sha256: cfg.native_artifact_sha256.clone(),
        native_fingerprint,
    })
}

/// Registers (or clears with `None`) an in-memory embedded `nv_updater_config.json` payload
/// supplied by mobile/embedded hosts (such as Android `AssetManager`) before engine creation.
pub fn set_embedded_config_json(raw: Option<&[u8]>) -> Result<(), UpdaterError> {
    let next = match raw {
        Some(bytes) if !bytes.is_empty() => {
            if bytes.len() > MAX_MANIFEST_BYTES as usize {
                return Err(UpdaterError::PayloadTooLarge {
                    actual: bytes.len() as u64,
                    max: u64::from(MAX_MANIFEST_BYTES),
                });
            }
            // Validate JSON parses cleanly before storing.
            let _ = UpdaterRuntimeConfig::from_json_bytes(bytes)?;
            Some(bytes.to_vec())
        }
        _ => None,
    };
    *EMBEDDED_CONFIG_JSON
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = next;
    Ok(())
}

/// Publishes store identifiers (`app_store_id`, `msix_appinstaller_uri`) from
/// [`UpdaterRuntimeConfig`] so thin Apple/Windows platform leaves can query them over C ABI.
pub fn publish_runtime_store_hints(
    app_store_id: Option<&str>,
    msix_appinstaller_uri: Option<&str>,
) {
    *RUNTIME_APP_STORE_ID
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = app_store_id.map(str::to_owned);
    *RUNTIME_MSIX_URI.lock().unwrap_or_else(|e| e.into_inner()) =
        msix_appinstaller_uri.map(str::to_owned);
}

/// Returns the currently configured Apple App Store numeric identifier, if any.
#[must_use]
pub fn runtime_app_store_id() -> Option<String> {
    RUNTIME_APP_STORE_ID
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .or_else(|| UpdaterRuntimeConfig::discover().ok().flatten().and_then(|c| c.app_store_id))
}

/// Returns the currently configured Windows MSIX `.appinstaller` HTTPS URI, if any.
#[must_use]
pub fn runtime_msix_appinstaller_uri() -> Option<String> {
    RUNTIME_MSIX_URI
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .or_else(|| {
            UpdaterRuntimeConfig::discover()
                .ok()
                .flatten()
                .and_then(|c| c.msix_appinstaller_uri)
        })
}

/// C ABI hook invoked by Android `Startup.kt` (or any embedded host) to supply
/// `assets/nv_updater_config.json` bytes before the updater engine is constructed.
///
/// Pass `len == 0` to clear any previously registered embedded config.
///
/// # Safety
/// When `len > 0`, `ptr` must point to `len` readable UTF-8 JSON bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_set_embedded_config_json(ptr: *const u8, len: usize) -> i32 {
    if len == 0 {
        let _ = set_embedded_config_json(None);
        return NvModStatus::Ok as i32;
    }
    if ptr.is_null() {
        return NvModStatus::InvalidArg as i32;
    }
    // SAFETY: Caller guarantees `ptr..len` is valid for reads.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    match set_embedded_config_json(Some(bytes)) {
        Ok(()) => NvModStatus::Ok as i32,
        Err(ref err) => crate::error::updater_error_to_status(err) as i32,
    }
}

/// C ABI accessor writing the configured `app_store_id` from [`UpdaterRuntimeConfig`] into `out_buf`.
///
/// # Safety
/// Non-null output pointers must be valid for writes up to `out_cap`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_get_app_store_id(
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    let val = runtime_app_store_id().unwrap_or_default();
    // SAFETY: Forwarded C-ABI output buffer contract.
    unsafe { write_c_str_out(val.as_bytes(), out_buf, out_cap, out_len) }
}

/// C ABI accessor writing the configured `msix_appinstaller_uri` from [`UpdaterRuntimeConfig`] into `out_buf`.
///
/// # Safety
/// Non-null output pointers must be valid for writes up to `out_cap`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nv_updater_get_msix_appinstaller_uri(
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    let val = runtime_msix_appinstaller_uri().unwrap_or_default();
    // SAFETY: Forwarded C-ABI output buffer contract.
    unsafe { write_c_str_out(val.as_bytes(), out_buf, out_cap, out_len) }
}

unsafe fn write_c_str_out(
    src: &[u8],
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if !out_len.is_null() {
        // SAFETY: Non-null caller output pointer.
        unsafe {
            *out_len = src.len();
        }
    }
    if src.is_empty() {
        return NvModStatus::Ok as i32;
    }
    if out_buf.is_null() || out_cap < src.len() {
        return NvHostStatus::BufferTooSmall as i32;
    }
    // SAFETY: Caller guarantees `out_buf` has `out_cap >= src.len()` writable bytes.
    unsafe {
        core::ptr::copy_nonoverlapping(src.as_ptr(), out_buf, src.len());
    }
    NvModStatus::Ok as i32
}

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
    /// Optional separate OTA release channel (defaults to `channel` when `None`).
    pub ota_channel: Option<String>,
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
    /// Explicit host module list from `nv_updater_config.json` (`host_modules`), forwarded into
    /// [`HostAbiInfo::installed_modules`](crate::spi::HostAbiInfo::installed_modules).
    pub host_modules: Vec<String>,
    /// Optional numeric Apple App Store identifier (for iOS/macOS App Store sheets & lookups).
    pub app_store_id: Option<String>,
    /// Optional HTTPS `.appinstaller` URI for sideloaded Windows MSIX updates.
    pub msix_appinstaller_uri: Option<String>,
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
            ota_channel: None,
            endpoints: Vec::new(),
            ota_endpoints: Vec::new(),
            pubkeys: Vec::new(),
            data_dir: None,
            delta: true,
            sparkle: SparkleRuntimeConfig::default(),
            auto_check: true,
            installed_modules: vec!["updater".to_owned()],
            host_modules: Vec::new(),
            app_store_id: None,
            msix_appinstaller_uri: None,
            target_path: None,
        }
    }
}

impl UpdaterRuntimeConfig {
    /// Returns the effective OTA channel (`ota_channel` if non-empty, else `channel`).
    #[must_use]
    pub fn effective_ota_channel(&self) -> &str {
        self.ota_channel
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.channel)
    }

    /// Returns the effective linked host modules for OTA `AbiCompatibility` checks.
    #[must_use]
    pub fn effective_host_modules(&self) -> Vec<String> {
        if !self.host_modules.is_empty() {
            self.host_modules.clone()
        } else {
            self.installed_modules.clone()
        }
    }

    /// Discovers `nv_updater_config.json` in priority order:
    /// 1. `NV_UPDATER_CONFIG_PATH` environment variable (fails with `InvalidConfig` if set & unreadable/invalid)
    /// 2. In-memory embedded config registered via [`nv_updater_set_embedded_config_json`] (Android `AssetManager`)
    /// 3. `<exe_dir>/nv_updater_config.json`
    /// 4. macOS app bundle `<bundle>.app/Contents/Resources/nv_updater_config.json`
    pub fn discover() -> Result<Option<Self>, UpdaterError> {
        if let Ok(env_path) = std::env::var(UPDATER_CONFIG_PATH_ENV) {
            let trimmed = env_path.trim();
            if !trimmed.is_empty() {
                return Self::from_file(Path::new(trimmed)).map(Some);
            }
        }
        if let Some(embedded) = EMBEDDED_CONFIG_JSON
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Self::from_json_bytes(&embedded).map(Some);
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
                "ota_channel" => cfg.ota_channel = parse_opt_str(&mut s)?,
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
                "host_modules" => cfg.host_modules = parse_str_array(&mut s)?,
                "app_store_id" => cfg.app_store_id = parse_opt_str(&mut s)?,
                "msix_appinstaller_uri" => cfg.msix_appinstaller_uri = parse_opt_str(&mut s)?,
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
        if let Some(ref store_id) = self.app_store_id
            && (store_id.is_empty() || !store_id.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(UpdaterError::InvalidConfig(format!(
                "invalid numeric `app_store_id`: `{store_id}`"
            )));
        }
        if let Some(ref uri) = self.msix_appinstaller_uri {
            validate_update_url("config.msix_appinstaller_uri", uri)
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
