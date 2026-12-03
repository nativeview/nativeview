//! Declarative `nve.toml` app manifest schema (`#[serde(deny_unknown_fields)]`) and
//! deterministic platform manifest emitters (macOS/iOS `Info.plist`, Apple entitlements,
//! Android `AndroidManifest.xml`, and Web MV3 `manifest.json`).

#[path = "manifest_emit.rs"]
mod emit;
#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Component, Path};

use serde::Deserialize;

/// Cargo package metadata passed to platform manifest emitters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestAppInfo {
    pub package_name: String,
    pub package_version: String,
    pub lib_name: String,
}

impl ManifestAppInfo {
    pub fn new(package_name: impl Into<String>, package_version: impl Into<String>, lib_name: impl Into<String>) -> Self {
        Self {
            package_name: package_name.into(),
            package_version: package_version.into(),
            lib_name: lib_name.into(),
        }
    }
}

/// Build-time process presence declared in `[app].presence`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AppPresenceConfig {
    /// Normal foreground app (`LSUIElement = false`).
    #[default]
    Standard,
    /// Resident background / menu-bar app (`LSUIElement = true`).
    Accessory,
    /// Starts as Accessory without a Dock launch bounce (`LSUIElement = true`) and promotes when windows open.
    Adaptive,
}

impl AppPresenceConfig {
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        match raw {
            "standard" => Ok(Self::Standard),
            "accessory" => Ok(Self::Accessory),
            "adaptive" => Ok(Self::Adaptive),
            other => Err(ManifestError::InvalidField {
                field: "app.presence",
                reason: format!("invalid value '{other}' (expected \"standard\", \"accessory\", or \"adaptive\")"),
            }),
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Accessory => "accessory",
            Self::Adaptive => "adaptive",
        }
    }

    #[must_use]
    pub const fn requires_macos_ls_ui_element(self) -> bool {
        matches!(self, Self::Accessory | Self::Adaptive)
    }
}

/// Typed Apple entitlement plist value (`Bool`, `String`, or `Array<String>`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum EntitlementValue {
    Bool(bool),
    String(String),
    Array(Vec<String>),
}

/// Optional per-OS default host shell overrides (`[app.shell]`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AppShellSection {
    pub macos: Option<String>,
    pub linux: Option<String>,
    pub windows: Option<String>,
}

/// `[app]` section of `nve.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AppSection {
    pub name: Option<String>,
    pub id: Option<String>,
    pub executable: Option<String>,
    pub presence: AppPresenceConfig,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub multi_scene: bool,
    pub pip: bool,
    pub shell: AppShellSection,
}

/// `[apple]` section of `nve.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppleSection {
    pub min_macos: String,
    pub min_ios: String,
    pub url_schemes: Vec<String>,
    pub usage_descriptions: BTreeMap<String, String>,
    pub entitlements: BTreeMap<String, EntitlementValue>,
}

impl Default for AppleSection {
    fn default() -> Self {
        Self {
            min_macos: "13.0".to_owned(),
            min_ios: "17.0".to_owned(),
            url_schemes: Vec::new(),
            usage_descriptions: BTreeMap::new(),
            entitlements: BTreeMap::new(),
        }
    }
}

/// `[android]` section of `nve.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidSection {
    pub min_sdk: u32,
    pub target_sdk: u32,
    pub permissions: Vec<String>,
}

impl Default for AndroidSection {
    fn default() -> Self {
        Self { min_sdk: 24, target_sdk: 35, permissions: Vec::new() }
    }
}

/// `[web.extension]` section of `nve.toml` (Manifest V3 browser extension).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebExtensionSection {
    pub name: Option<String>,
    pub popup: String,
    pub service_worker: String,
    pub assets: Vec<String>,
}

impl Default for WebExtensionSection {
    fn default() -> Self {
        Self {
            name: None,
            popup: "popup.html".to_owned(),
            service_worker: "background.js".to_owned(),
            assets: Vec::new(),
        }
    }
}

/// `[web]` section of `nve.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebSection {
    pub root: String,
    pub index: String,
    pub extension: Option<WebExtensionSection>,
}

impl Default for WebSection {
    fn default() -> Self {
        Self { root: "web".to_owned(), index: "index.html".to_owned(), extension: None }
    }
}

/// Root validated `nve.toml` manifest.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NveManifest {
    pub app: AppSection,
    pub apple: AppleSection,
    pub android: AndroidSection,
    pub web: WebSection,
}

/// Errors returned when parsing, validating, or emitting `nve.toml` manifests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    Io(String),
    TomlParse(String),
    InvalidField { field: &'static str, reason: String },
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "failed to read nve.toml: {msg}"),
            Self::TomlParse(msg) => write!(f, "invalid nve.toml: {msg}"),
            Self::InvalidField { field, reason } => write!(f, "invalid nve.toml field '{field}': {reason}"),
        }
    }
}

impl std::error::Error for ManifestError {}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNveManifest {
    #[serde(default)]
    app: RawAppSection,
    #[serde(default)]
    apple: RawAppleSection,
    #[serde(default)]
    android: RawAndroidSection,
    #[serde(default)]
    web: RawWebSection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppShellSection {
    macos: Option<String>,
    linux: Option<String>,
    windows: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppSection {
    name: Option<String>,
    id: Option<String>,
    executable: Option<String>,
    presence: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    #[serde(default)]
    multi_scene: bool,
    #[serde(default)]
    pip: bool,
    #[serde(default)]
    shell: RawAppShellSection,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppleSection {
    min_macos: Option<String>,
    min_ios: Option<String>,
    #[serde(default)]
    url_schemes: Vec<String>,
    #[serde(default)]
    usage_descriptions: BTreeMap<String, String>,
    #[serde(default)]
    entitlements: BTreeMap<String, EntitlementValue>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAndroidSection {
    min_sdk: Option<u32>,
    target_sdk: Option<u32>,
    #[serde(default)]
    permissions: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWebExtensionSection {
    name: Option<String>,
    popup: Option<String>,
    service_worker: Option<String>,
    #[serde(default)]
    assets: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWebSection {
    root: Option<String>,
    index: Option<String>,
    extension: Option<RawWebExtensionSection>,
}

pub(crate) fn validate_non_empty_label(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ManifestError::InvalidField { field, reason: "must not be empty".to_owned() });
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must not contain ASCII control characters".to_owned(),
        });
    }
    Ok(trimmed.to_owned())
}

pub(crate) fn validate_single_filename(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if trimmed.starts_with('.')
        || trimmed.chars().any(char::is_whitespace)
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('?')
        || trimmed.contains('#')
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must be a single filename without leading '.', whitespace, or path separators".to_owned(),
        });
    }
    let mut comps = Path::new(&trimmed).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(trimmed),
        _ => Err(ManifestError::InvalidField {
            field,
            reason: "must be a single normal filename component".to_owned(),
        }),
    }
}

pub(crate) fn validate_app_id(field: &'static str, value: &str) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    let valid_chars = trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    if !valid_chars
        || trimmed.starts_with('.')
        || trimmed.ends_with('.')
        || trimmed.starts_with('-')
        || trimmed.ends_with('-')
        || trimmed.contains("..")
        || !trimmed.bytes().any(|b| b.is_ascii_alphanumeric())
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must contain only reverse-DNS-safe characters ([A-Za-z0-9.-]) without leading/trailing '.' or '-' or '..'".to_owned(),
        });
    }
    Ok(trimmed)
}

pub(crate) fn validate_rel_asset_path(field: &'static str, value: &str) -> Result<String, ManifestError> {
    validate_rel_path_inner(field, value, false)
}

fn validate_rel_path_inner(
    field: &'static str,
    value: &str,
    allow_dot_dir: bool,
) -> Result<String, ManifestError> {
    let trimmed = validate_non_empty_label(field, value)?;
    if trimmed.contains('\\') || trimmed.contains(':') || trimmed.contains('?') || trimmed.contains('#') {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must be a clean relative path without '\\', ':', '?', or '#'".to_owned(),
        });
    }
    if allow_dot_dir && trimmed == "." {
        return Ok(trimmed);
    }
    let mut count = 0usize;
    for comp in Path::new(&trimmed).components() {
        match comp {
            Component::Normal(_) => count += 1,
            _ => {
                return Err(ManifestError::InvalidField {
                    field,
                    reason: "must contain only normal relative path segments (no leading '/', '.', or '..')".to_owned(),
                });
            }
        }
    }
    if count == 0 {
        return Err(ManifestError::InvalidField {
            field,
            reason: "must not be empty".to_owned(),
        });
    }
    Ok(trimmed)
}

fn validate_shell_choice(field: &'static str, raw: Option<String>, allowed: &[&str]) -> Result<Option<String>, ManifestError> {
    let Some(val) = raw else { return Ok(None) };
    let trimmed = val.trim();
    if let Some(&canonical) = allowed.iter().find(|&&cand| cand.eq_ignore_ascii_case(trimmed)) {
        Ok(Some(canonical.to_owned()))
    } else {
        Err(ManifestError::InvalidField {
            field,
            reason: format!("invalid shell '{val}' (expected one of: {})", allowed.join(", ")),
        })
    }
}

fn to_pascal_case(raw: &str) -> String {
    let mut out = String::new();
    for word in raw.split(|c: char| !c.is_ascii_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.extend(chars);
        }
    }
    out
}

impl NveManifest {
    /// Parses and validates an `nve.toml` document string.
    pub fn parse_toml(src: &str) -> Result<Self, ManifestError> {
        let raw: RawNveManifest =
            toml::from_str(src).map_err(|e| ManifestError::TomlParse(e.to_string()))?;

        let presence = match raw.app.presence.as_deref() {
            Some(s) => AppPresenceConfig::parse(s)?,
            None => AppPresenceConfig::Standard,
        };
        let name = raw.app.name.as_deref().map(|v| validate_non_empty_label("app.name", v)).transpose()?;
        let id = raw.app.id.as_deref().map(|v| validate_app_id("app.id", v)).transpose()?;
        let executable = raw
            .app
            .executable
            .as_deref()
            .map(|v| validate_single_filename("app.executable", v))
            .transpose()?;
        if let Some(0) = raw.app.width {
            return Err(ManifestError::InvalidField { field: "app.width", reason: "must be >= 1".to_owned() });
        }
        if let Some(0) = raw.app.height {
            return Err(ManifestError::InvalidField { field: "app.height", reason: "must be >= 1".to_owned() });
        }
        let shell = AppShellSection {
            macos: validate_shell_choice("app.shell.macos", raw.app.shell.macos, &["macos", "skia"])?,
            linux: validate_shell_choice("app.shell.linux", raw.app.shell.linux, &["gtk", "qt", "skia"])?,
            windows: validate_shell_choice("app.shell.windows", raw.app.shell.windows, &["windows", "skia"])?,
        };

        let mut url_schemes = Vec::with_capacity(raw.apple.url_schemes.len());
        for s in raw.apple.url_schemes {
            url_schemes.push(validate_non_empty_label("apple.url_schemes", &s)?);
        }
        let mut usage_descriptions = BTreeMap::new();
        for (k, v) in raw.apple.usage_descriptions {
            usage_descriptions.insert(
                validate_non_empty_label("apple.usage_descriptions", &k)?,
                validate_non_empty_label("apple.usage_descriptions", &v)?,
            );
        }
        let mut entitlements = BTreeMap::new();
        for (k, v) in raw.apple.entitlements {
            let key = validate_non_empty_label("apple.entitlements", &k)?;
            let validated_val = match v {
                EntitlementValue::Bool(b) => EntitlementValue::Bool(b),
                EntitlementValue::String(s) => {
                    EntitlementValue::String(validate_non_empty_label("apple.entitlements", &s)?)
                }
                EntitlementValue::Array(items) => {
                    let mut clean = Vec::with_capacity(items.len());
                    for item in items {
                        clean.push(validate_non_empty_label("apple.entitlements", &item)?);
                    }
                    EntitlementValue::Array(clean)
                }
            };
            entitlements.insert(key, validated_val);
        }
        let apple = AppleSection {
            min_macos: match raw.apple.min_macos.as_deref() {
                Some(v) => emit::validate_apple_version("apple.min_macos", v)?,
                None => "13.0".to_owned(),
            },
            min_ios: match raw.apple.min_ios.as_deref() {
                Some(v) => emit::validate_apple_version("apple.min_ios", v)?,
                None => "17.0".to_owned(),
            },
            url_schemes,
            usage_descriptions,
            entitlements,
        };

        let mut permissions = Vec::with_capacity(raw.android.permissions.len());
        for p in raw.android.permissions {
            permissions.push(validate_non_empty_label("android.permissions", &p)?);
        }
        let min_sdk = raw.android.min_sdk.unwrap_or(24);
        let target_sdk = raw.android.target_sdk.unwrap_or(35);
        if min_sdk == 0 || target_sdk == 0 || min_sdk > target_sdk {
            return Err(ManifestError::InvalidField {
                field: "android.min_sdk",
                reason: format!("must satisfy 1 <= min_sdk ({min_sdk}) <= target_sdk ({target_sdk})"),
            });
        }
        let android = AndroidSection { min_sdk, target_sdk, permissions };

        let web_root = match raw.web.root.as_deref() {
            Some(v) => validate_rel_path_inner("web.root", v, true)?,
            None => "web".to_owned(),
        };
        let web_index = match raw.web.index.as_deref() {
            Some(v) => validate_rel_asset_path("web.index", v)?,
            None => "index.html".to_owned(),
        };
        let extension = match raw.web.extension {
            Some(ext) => {
                let ext_name = ext
                    .name
                    .as_deref()
                    .map(|v| validate_non_empty_label("web.extension.name", v))
                    .transpose()?;
                let popup = match ext.popup.as_deref() {
                    Some(v) => validate_rel_asset_path("web.extension.popup", v)?,
                    None => "popup.html".to_owned(),
                };
                let service_worker = match ext.service_worker.as_deref() {
                    Some(v) => validate_rel_asset_path("web.extension.service_worker", v)?,
                    None => "background.js".to_owned(),
                };
                let mut assets = Vec::with_capacity(ext.assets.len());
                for a in ext.assets {
                    assets.push(validate_rel_asset_path("web.extension.assets", &a)?);
                }
                Some(WebExtensionSection { name: ext_name, popup, service_worker, assets })
            }
            None => None,
        };

        Ok(Self {
            app: AppSection {
                name,
                id,
                executable,
                presence,
                width: raw.app.width,
                height: raw.app.height,
                multi_scene: raw.app.multi_scene,
                pip: raw.app.pip,
                shell,
            },
            apple,
            android,
            web: WebSection { root: web_root, index: web_index, extension },
        })
    }

    /// Loads `nve.toml` from `path`.
    pub fn load_file(path: &Path) -> Result<Self, ManifestError> {
        let raw = fs::read_to_string(path)
            .map_err(|e| ManifestError::Io(format!("{}: {e}", path.display())))?;
        Self::parse_toml(&raw)
    }

    /// Strictly loads `<manifest_dir>/nve.toml` if present, else returns [`Self::default`].
    pub fn load_for_dir(manifest_dir: &Path) -> Result<Self, ManifestError> {
        let path = manifest_dir.join("nve.toml");
        if path.is_file() { Self::load_file(&path) } else { Ok(Self::default()) }
    }

    /// Resolved human-readable app display name (defaults to `info.package_name`).
    #[must_use]
    pub fn resolved_name(&self, info: &ManifestAppInfo) -> String {
        self.app.name.clone().unwrap_or_else(|| info.package_name.clone())
    }

    /// Resolved reverse-DNS app identifier (defaults to `dev.nve.<sanitized_lib_name>`).
    #[must_use]
    pub fn resolved_id(&self, info: &ManifestAppInfo) -> String {
        if let Some(id) = &self.app.id {
            return id.clone();
        }
        let sanitized: String = info
            .lib_name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '.' })
            .collect();
        let compact: String = sanitized
            .split('.')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(".");
        format!("dev.nve.{}", if compact.is_empty() { "app" } else { &compact })
    }

    /// Resolved Mach-O / executable name (defaults to `PascalCase(app.name)` or `info.lib_name`).
    #[must_use]
    pub fn resolved_executable(&self, info: &ManifestAppInfo) -> String {
        if let Some(exe) = &self.app.executable {
            return exe.clone();
        }
        if let Some(name) = &self.app.name {
            let pascal = to_pascal_case(name);
            if !pascal.is_empty() {
                return pascal;
            }
        }
        info.lib_name.clone()
    }

    /// Returns `true` when macOS requires a signed `.app` bundle (TCC usage descriptions,
    /// entitlements, or non-standard `LSUIElement` presence).
    #[must_use]
    pub fn requires_macos_app_bundle(&self) -> bool {
        !self.apple.usage_descriptions.is_empty()
            || !self.apple.entitlements.is_empty()
            || self.app.presence != AppPresenceConfig::Standard
    }

    /// Emits a complete macOS XML `Info.plist`.
    #[must_use]
    pub fn emit_macos_info_plist(&self, info: &ManifestAppInfo, bundle_id_override: Option<&str>) -> String {
        emit::emit_macos_info_plist(self, info, bundle_id_override)
    }

    /// Emits a complete iOS/iPadOS XML `Info.plist` (including `NveIosSceneDelegate`).
    #[must_use]
    pub fn emit_ios_info_plist(&self, info: &ManifestAppInfo) -> String {
        emit::emit_ios_info_plist(self, info, false)
    }

    /// Emits an iOS Simulator `Info.plist` including the `nve://` pairing scheme and local-network usage description.
    #[must_use]
    pub fn emit_ios_sim_info_plist(&self, info: &ManifestAppInfo) -> String {
        emit::emit_ios_info_plist(self, info, true)
    }

    /// Emits an Apple entitlements XML plist when `[apple.entitlements]` is non-empty.
    #[must_use]
    pub fn emit_apple_entitlements_plist(&self) -> Option<String> {
        emit::emit_apple_entitlements_plist(self, false)
    }

    /// Emits iOS-compatible Apple entitlements (omitting macOS App Sandbox-only `com.apple.security.*` keys).
    #[must_use]
    pub fn emit_ios_entitlements_plist(&self) -> Option<String> {
        emit::emit_apple_entitlements_plist(self, true)
    }

    /// Emits a complete Android `AndroidManifest.xml`.
    #[must_use]
    pub fn emit_android_manifest_xml(&self, info: &ManifestAppInfo) -> String {
        emit::emit_android_manifest_xml(self, info)
    }

    /// Emits a Manifest V3 browser extension `manifest.json` (always including `'wasm-unsafe-eval'` CSP).
    pub fn emit_web_mv3_manifest_json(&self, info: &ManifestAppInfo) -> Result<String, ManifestError> {
        emit::emit_web_mv3_manifest_json(self, info)
    }
}
