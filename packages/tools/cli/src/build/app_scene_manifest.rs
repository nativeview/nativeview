//! `nve.toml` `[app_scene]` config parser and pure platform manifest fragment emitters for
//! macOS (`Info.plist`), iPadOS/visionOS (`Info.plist`), Android (`AndroidManifest.xml`), and
//! Web Browser Extensions (Manifest V3 `manifest.json`).

use std::fmt;
use std::fs;
use std::path::Path;

use serde::Deserialize;
use serde_json::{json, Value};

/// Build-time process presence declared in `nve.toml` `[app_scene]`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AppScenePresenceConfig {
    /// Normal foreground app (`LSUIElement = false`).
    #[default]
    Standard,
    /// Resident background / menu-bar app (`LSUIElement = true`).
    Accessory,
    /// Starts as Accessory without a Dock launch bounce (`LSUIElement = true`) and promotes
    /// dynamically at runtime when visible windows open.
    Adaptive,
}

impl AppScenePresenceConfig {
    /// Parses `"standard" | "accessory" | "adaptive"` strictly.
    pub fn parse(raw: &str) -> Result<Self, AppSceneManifestError> {
        match raw {
            "standard" => Ok(Self::Standard),
            "accessory" => Ok(Self::Accessory),
            "adaptive" => Ok(Self::Adaptive),
            other => Err(AppSceneManifestError::InvalidPresence(other.to_owned())),
        }
    }

    /// Whether macOS `Info.plist` should set `LSUIElement = true` to avoid a Dock launch bounce.
    #[must_use]
    #[inline]
    pub const fn requires_macos_ls_ui_element(self) -> bool {
        matches!(self, Self::Accessory | Self::Adaptive)
    }
}

/// Validated `[app_scene]` manifest configuration loaded from `nve.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSceneManifestConfig {
    pub presence: AppScenePresenceConfig,
    pub supports_multi_scene: bool,
    pub supports_pip: bool,
    pub extension_name: Option<String>,
    pub extension_version: String,
    pub extension_popup: String,
    pub extension_service_worker: String,
}

impl Default for AppSceneManifestConfig {
    fn default() -> Self {
        Self {
            presence: AppScenePresenceConfig::Standard,
            supports_multi_scene: false,
            supports_pip: false,
            extension_name: None,
            extension_version: "0.1.0".to_owned(),
            extension_popup: "popup.html".to_owned(),
            extension_service_worker: "background.js".to_owned(),
        }
    }
}

/// Errors returned when parsing or validating `[app_scene]` config or emitting manifests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppSceneManifestError {
    Io(String),
    TomlParse(String),
    InvalidPresence(String),
    InvalidField { field: &'static str, reason: String },
}

impl fmt::Display for AppSceneManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "failed to read nve.toml: {msg}"),
            Self::TomlParse(msg) => write!(f, "invalid [app_scene] TOML: {msg}"),
            Self::InvalidPresence(val) => write!(
                f,
                "invalid [app_scene].presence '{val}' (expected \"standard\", \"accessory\", or \"adaptive\")"
            ),
            Self::InvalidField { field, reason } => {
                write!(f, "invalid [app_scene].{field}: {reason}")
            }
        }
    }
}

impl std::error::Error for AppSceneManifestError {}

#[derive(Debug, Deserialize)]
struct RawNveToml {
    #[serde(default)]
    app_scene: Option<RawAppSceneSection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppSceneSection {
    presence: Option<String>,
    #[serde(default)]
    supports_multi_scene: bool,
    #[serde(default)]
    supports_pip: bool,
    extension_name: Option<String>,
    extension_version: Option<String>,
    extension_popup: Option<String>,
    extension_service_worker: Option<String>,
}

fn validate_rel_asset_path(field: &'static str, value: &str) -> Result<String, AppSceneManifestError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(AppSceneManifestError::InvalidField {
            field,
            reason: "must not be empty".to_owned(),
        });
    }
    if trimmed.starts_with('/') || trimmed.contains("..") || trimmed.contains('\\') {
        return Err(AppSceneManifestError::InvalidField {
            field,
            reason: "must be a clean relative asset path without leading '/' or '..'".to_owned(),
        });
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err(AppSceneManifestError::InvalidField {
            field,
            reason: "must not contain ASCII control characters".to_owned(),
        });
    }
    Ok(trimmed.to_owned())
}

fn validate_non_empty_label(field: &'static str, value: &str) -> Result<String, AppSceneManifestError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(AppSceneManifestError::InvalidField {
            field,
            reason: "must not be empty".to_owned(),
        });
    }
    if trimmed.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Err(AppSceneManifestError::InvalidField {
            field,
            reason: "must not contain ASCII control characters".to_owned(),
        });
    }
    Ok(trimmed.to_owned())
}

/// Parses and validates an `[app_scene]` table from an `nve.toml` document string.
///
/// Missing `[app_scene]` returns [`AppSceneManifestConfig::default`]. Unknown keys inside
/// `[app_scene]` or invalid `presence` values are rejected with actionable errors.
pub fn parse_app_scene_toml(toml_src: &str) -> Result<AppSceneManifestConfig, AppSceneManifestError> {
    let parsed: RawNveToml = toml::from_str(toml_src)
        .map_err(|e| AppSceneManifestError::TomlParse(e.to_string()))?;
    let Some(section) = parsed.app_scene else {
        return Ok(AppSceneManifestConfig::default());
    };
    let presence = match section.presence.as_deref() {
        Some(raw) => AppScenePresenceConfig::parse(raw)?,
        None => AppScenePresenceConfig::Standard,
    };
    let extension_name = match section.extension_name.as_deref() {
        Some(name) => Some(validate_non_empty_label("extension_name", name)?),
        None => None,
    };
    let extension_version = match section.extension_version.as_deref() {
        Some(ver) => validate_non_empty_label("extension_version", ver)?,
        None => "0.1.0".to_owned(),
    };
    let extension_popup = match section.extension_popup.as_deref() {
        Some(p) => validate_rel_asset_path("extension_popup", p)?,
        None => "popup.html".to_owned(),
    };
    let extension_service_worker = match section.extension_service_worker.as_deref() {
        Some(sw) => validate_rel_asset_path("extension_service_worker", sw)?,
        None => "background.js".to_owned(),
    };
    Ok(AppSceneManifestConfig {
        presence,
        supports_multi_scene: section.supports_multi_scene,
        supports_pip: section.supports_pip,
        extension_name,
        extension_version,
        extension_popup,
        extension_service_worker,
    })
}

/// Loads and validates `[app_scene]` from an `nve.toml` file on disk.
#[allow(dead_code)]
pub fn load_app_scene_config(path: &Path) -> Result<AppSceneManifestConfig, AppSceneManifestError> {
    let raw = fs::read_to_string(path)
        .map_err(|e| AppSceneManifestError::Io(format!("{}: {e}", path.display())))?;
    parse_app_scene_toml(&raw)
}

/// Emits the macOS `Info.plist` XML fragment setting `LSUIElement` (`<true/>` for
/// `"accessory"` and `"adaptive"`, `<false/>` for `"standard"`).
#[must_use]
pub fn emit_macos_info_plist_fragment(cfg: &AppSceneManifestConfig) -> String {
    let value = if cfg.presence.requires_macos_ls_ui_element() {
        "<true/>"
    } else {
        "<false/>"
    };
    format!("<key>LSUIElement</key>\n{value}\n")
}

/// Emits the iPadOS / visionOS `Info.plist` XML fragment configuring
/// `UIApplicationSceneManifest` -> `UIApplicationSupportsMultipleScenes`.
#[must_use]
pub fn emit_ipados_visionos_info_plist_fragment(cfg: &AppSceneManifestConfig) -> String {
    let value = if cfg.supports_multi_scene {
        "<true/>"
    } else {
        "<false/>"
    };
    format!(
        "<key>UIApplicationSceneManifest</key>\n\
         <dict>\n\
         \t<key>UIApplicationSupportsMultipleScenes</key>\n\
         \t{value}\n\
         </dict>\n"
    )
}

/// Emits deterministic Android `<activity>` XML attributes for multi-window & PiP.
#[must_use]
pub fn emit_android_manifest_activity_attrs(cfg: &AppSceneManifestConfig) -> String {
    let mut lines = vec![
        format!(
            "android:resizeableActivity=\"{}\"",
            if cfg.supports_multi_scene { "true" } else { "false" }
        ),
        format!(
            "android:supportsPictureInPicture=\"{}\"",
            if cfg.supports_pip { "true" } else { "false" }
        ),
    ];
    if cfg.supports_pip {
        lines.push(
            "android:configChanges=\"screenSize|smallestScreenSize|screenLayout|orientation\""
                .to_owned(),
        );
    }
    lines.join("\n") + "\n"
}

/// Emits a deterministic Manifest V3 Browser Extension `manifest.json` (`manifest_version: 3`,
/// `action.default_popup`, `background.service_worker`).
pub fn emit_web_extension_manifest_json(
    cfg: &AppSceneManifestConfig,
    app_name: &str,
) -> Result<String, AppSceneManifestError> {
    let resolved_name = match cfg.extension_name.as_deref() {
        Some(n) => validate_non_empty_label("extension_name", n)?,
        None => validate_non_empty_label("app_name", app_name)?,
    };
    let manifest: Value = json!({
        "manifest_version": 3,
        "name": resolved_name,
        "version": cfg.extension_version,
        "action": {
            "default_popup": cfg.extension_popup,
        },
        "background": {
            "service_worker": cfg.extension_service_worker,
            "type": "module",
        },
    });
    serde_json::to_string_pretty(&manifest)
        .map(|s| s + "\n")
        .map_err(|e| AppSceneManifestError::InvalidField {
            field: "manifest.json",
            reason: e.to_string(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_and_full_app_scene_table() {
        let empty = parse_app_scene_toml("").expect("empty nve.toml uses defaults");
        assert_eq!(empty, AppSceneManifestConfig::default());
        assert!(!empty.presence.requires_macos_ls_ui_element());

        let full = parse_app_scene_toml(
            r#"
[package]
name = "sync-menubar"

[app_scene]
presence = "adaptive"
supports_multi_scene = true
supports_pip = true
extension_name = "Sync Companion"
extension_version = "1.2.3"
extension_popup = "ui/popup.html"
extension_service_worker = "sw/background.js"
"#,
        )
        .expect("valid full config");
        assert_eq!(full.presence, AppScenePresenceConfig::Adaptive);
        assert!(full.presence.requires_macos_ls_ui_element());
        assert!(full.supports_multi_scene);
        assert!(full.supports_pip);
        assert_eq!(full.extension_name.as_deref(), Some("Sync Companion"));
        assert_eq!(full.extension_version, "1.2.3");
        assert_eq!(full.extension_popup, "ui/popup.html");
        assert_eq!(full.extension_service_worker, "sw/background.js");
    }

    #[test]
    fn emits_exact_macos_ipados_android_and_web_extension_manifests() {
        let adaptive = parse_app_scene_toml(
            r#"
[app_scene]
presence = "adaptive"
supports_multi_scene = true
supports_pip = true
"#,
        )
        .unwrap();

        assert_eq!(
            emit_macos_info_plist_fragment(&adaptive),
            "<key>LSUIElement</key>\n<true/>\n"
        );
        assert_eq!(
            emit_ipados_visionos_info_plist_fragment(&adaptive),
            "<key>UIApplicationSceneManifest</key>\n\
             <dict>\n\
             \t<key>UIApplicationSupportsMultipleScenes</key>\n\
             \t<true/>\n\
             </dict>\n"
        );
        assert_eq!(
            emit_android_manifest_activity_attrs(&adaptive),
            "android:resizeableActivity=\"true\"\n\
             android:supportsPictureInPicture=\"true\"\n\
             android:configChanges=\"screenSize|smallestScreenSize|screenLayout|orientation\"\n"
        );

        let ext_json = emit_web_extension_manifest_json(&adaptive, "NVE Monitor").unwrap();
        let parsed: Value = serde_json::from_str(&ext_json).expect("valid manifest.json");
        assert_eq!(parsed["manifest_version"], 3);
        assert_eq!(parsed["name"], "NVE Monitor");
        assert_eq!(parsed["version"], "0.1.0");
        assert_eq!(parsed["action"]["default_popup"], "popup.html");
        assert_eq!(parsed["background"]["service_worker"], "background.js");
        assert_eq!(parsed["background"]["type"], "module");

        // Accessory also sets LSUIElement = true; Standard sets LSUIElement = false.
        let accessory = parse_app_scene_toml("[app_scene]\npresence = \"accessory\"\n").unwrap();
        assert_eq!(
            emit_macos_info_plist_fragment(&accessory),
            "<key>LSUIElement</key>\n<true/>\n"
        );
        assert_eq!(
            emit_ipados_visionos_info_plist_fragment(&accessory),
            "<key>UIApplicationSceneManifest</key>\n\
             <dict>\n\
             \t<key>UIApplicationSupportsMultipleScenes</key>\n\
             \t<false/>\n\
             </dict>\n"
        );
        assert_eq!(
            emit_android_manifest_activity_attrs(&accessory),
            "android:resizeableActivity=\"false\"\n\
             android:supportsPictureInPicture=\"false\"\n"
        );

        let standard = parse_app_scene_toml("[app_scene]\npresence = \"standard\"\n").unwrap();
        assert_eq!(
            emit_macos_info_plist_fragment(&standard),
            "<key>LSUIElement</key>\n<false/>\n"
        );
    }

    #[test]
    fn rejects_invalid_presence_unknown_fields_and_bad_paths() {
        let bad_presence = parse_app_scene_toml("[app_scene]\npresence = \"menubar\"\n")
            .expect_err("unknown presence must fail");
        assert!(matches!(
            bad_presence,
            AppSceneManifestError::InvalidPresence(ref s) if s == "menubar"
        ));

        let unknown_key = parse_app_scene_toml("[app_scene]\npresense = \"adaptive\"\n")
            .expect_err("typo key must be rejected by deny_unknown_fields");
        assert!(matches!(unknown_key, AppSceneManifestError::TomlParse(_)));

        let bad_type = parse_app_scene_toml("[app_scene]\nsupports_pip = \"yes\"\n")
            .expect_err("non-bool supports_pip must fail");
        assert!(matches!(bad_type, AppSceneManifestError::TomlParse(_)));

        let traversal = parse_app_scene_toml("[app_scene]\nextension_popup = \"../evil.html\"\n")
            .expect_err("path traversal must fail");
        assert!(matches!(
            traversal,
            AppSceneManifestError::InvalidField { field: "extension_popup", .. }
        ));

        let empty_sw = parse_app_scene_toml("[app_scene]\nextension_service_worker = \"  \"\n")
            .expect_err("empty service worker must fail");
        assert!(matches!(
            empty_sw,
            AppSceneManifestError::InvalidField {
                field: "extension_service_worker",
                ..
            }
        ));

        let empty_name =
            emit_web_extension_manifest_json(&AppSceneManifestConfig::default(), "   ")
                .expect_err("blank app name must fail");
        assert!(matches!(
            empty_name,
            AppSceneManifestError::InvalidField { field: "app_name", .. }
        ));
    }
}
