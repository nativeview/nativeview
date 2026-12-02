//! `nve.toml` `[app_scene]` config parser and pure platform manifest fragment emitters for
//! macOS (`Info.plist`), iPadOS/visionOS (`Info.plist`), Android (`AndroidManifest.xml`), and
//! Web Browser Extensions (Manifest V3 `manifest.json`).

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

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
            Self::Io(msg) => write!(f, "failed to read/write app_scene manifest: {msg}"),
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
    if trimmed.starts_with('/')
        || trimmed.contains("..")
        || trimmed.contains('\\')
        || trimmed.contains(':')
        || trimmed.contains('?')
        || trimmed.contains('#')
    {
        return Err(AppSceneManifestError::InvalidField {
            field,
            reason: "must be a clean relative asset path without leading '/', '..', '\\', ':', '?', or '#'"
                .to_owned(),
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

/// Validates a Manifest V3 extension `version` (1–4 dot-separated integers in `0..=65535`).
fn validate_extension_version(value: &str) -> Result<String, AppSceneManifestError> {
    let trimmed = value.trim();
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return Err(AppSceneManifestError::InvalidField {
            field: "extension_version",
            reason: "must have 1 to 4 dot-separated numeric segments (0..=65535)".to_owned(),
        });
    }
    for part in &parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return Err(AppSceneManifestError::InvalidField {
                field: "extension_version",
                reason: "segments must be ASCII integers in 0..=65535".to_owned(),
            });
        }
        if part.parse::<u16>().is_err() {
            return Err(AppSceneManifestError::InvalidField {
                field: "extension_version",
                reason: "each segment must fit in 0..=65535".to_owned(),
            });
        }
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
        Some(ver) => validate_extension_version(ver)?,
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
pub fn load_app_scene_config(path: &Path) -> Result<AppSceneManifestConfig, AppSceneManifestError> {
    let raw = fs::read_to_string(path)
        .map_err(|e| AppSceneManifestError::Io(format!("{}: {e}", path.display())))?;
    parse_app_scene_toml(&raw)
}

/// Emits the macOS `Info.plist` XML fragment setting `LSUIElement` (`<true/>` for
/// `"accessory"` and `"adaptive"`, `<false/>` for `"standard"`) plus
/// `NSSupportsAutomaticTermination = <false/>` for resident accessory/adaptive apps.
#[must_use]
pub fn emit_macos_info_plist_fragment(cfg: &AppSceneManifestConfig) -> String {
    if cfg.presence.requires_macos_ls_ui_element() {
        "<key>LSUIElement</key>\n\
         <true/>\n\
         <key>NSSupportsAutomaticTermination</key>\n\
         <false/>\n"
            .to_owned()
    } else {
        "<key>LSUIElement</key>\n<false/>\n".to_owned()
    }
}

/// Emits the iPadOS / visionOS `Info.plist` XML fragment configuring
/// `UIApplicationSceneManifest` -> `UIApplicationSupportsMultipleScenes` and
/// `UISceneConfigurations` when multi-scene is enabled.
#[must_use]
pub fn emit_ipados_visionos_info_plist_fragment(cfg: &AppSceneManifestConfig) -> String {
    if cfg.supports_multi_scene {
        "<key>UIApplicationSceneManifest</key>\n\
         <dict>\n\
         \t<key>UIApplicationSupportsMultipleScenes</key>\n\
         \t<true/>\n\
         \t<key>UISceneConfigurations</key>\n\
         \t<dict>\n\
         \t\t<key>UIWindowSceneSessionRoleApplication</key>\n\
         \t\t<array>\n\
         \t\t\t<dict>\n\
         \t\t\t\t<key>UISceneConfigurationName</key>\n\
         \t\t\t\t<string>Default Configuration</string>\n\
         \t\t\t</dict>\n\
         \t\t</array>\n\
         \t</dict>\n\
         </dict>\n"
            .to_owned()
    } else {
        "<key>UIApplicationSceneManifest</key>\n\
         <dict>\n\
         \t<key>UIApplicationSupportsMultipleScenes</key>\n\
         \t<false/>\n\
         </dict>\n"
            .to_owned()
    }
}

/// Emits deterministic Android `<activity>` XML attributes for multi-window & PiP.
///
/// Android 8–11 requires `android:resizeableActivity="true"` for Picture-in-Picture, so
/// `supports_pip = true` always enables `resizeableActivity="true"` as well.
#[must_use]
pub fn emit_android_manifest_activity_attrs(cfg: &AppSceneManifestConfig) -> String {
    let resizeable = cfg.supports_multi_scene || cfg.supports_pip;
    let mut lines = vec![
        format!(
            "android:resizeableActivity=\"{}\"",
            if resizeable { "true" } else { "false" }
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
/// `action.default_popup`, `background.service_worker`), validating all fields even when `cfg`
/// was constructed directly in Rust.
pub fn emit_web_extension_manifest_json(
    cfg: &AppSceneManifestConfig,
    app_name: &str,
) -> Result<String, AppSceneManifestError> {
    let resolved_name = match cfg.extension_name.as_deref() {
        Some(n) => validate_non_empty_label("extension_name", n)?,
        None => validate_non_empty_label("app_name", app_name)?,
    };
    let version = validate_extension_version(&cfg.extension_version)?;
    let popup = validate_rel_asset_path("extension_popup", &cfg.extension_popup)?;
    let service_worker =
        validate_rel_asset_path("extension_service_worker", &cfg.extension_service_worker)?;
    let manifest: Value = json!({
        "manifest_version": 3,
        "name": resolved_name,
        "version": version,
        "action": {
            "default_popup": popup,
        },
        "background": {
            "service_worker": service_worker,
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

/// Writes all 4 `[app_scene]` platform manifest artifacts into `out_dir` and returns their paths.
pub fn write_app_scene_manifests(
    out_dir: &Path,
    cfg: &AppSceneManifestConfig,
    app_name: &str,
) -> Result<Vec<PathBuf>, AppSceneManifestError> {
    fs::create_dir_all(out_dir)
        .map_err(|e| AppSceneManifestError::Io(format!("{}: {e}", out_dir.display())))?;
    let files = [
        ("macos-info-plist-fragment.xml", emit_macos_info_plist_fragment(cfg)),
        (
            "ipados-visionos-info-plist-fragment.xml",
            emit_ipados_visionos_info_plist_fragment(cfg),
        ),
        (
            "android-activity-attrs.xml",
            emit_android_manifest_activity_attrs(cfg),
        ),
        (
            "web-extension-manifest.json",
            emit_web_extension_manifest_json(cfg, app_name)?,
        ),
    ];
    let mut written = Vec::with_capacity(files.len());
    for (name, content) in files {
        let path = out_dir.join(name);
        fs::write(&path, content)
            .map_err(|e| AppSceneManifestError::Io(format!("{}: {e}", path.display())))?;
        written.push(path);
    }
    Ok(written)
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
extension_version = "1.2.3.4"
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
        assert_eq!(full.extension_version, "1.2.3.4");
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

        let mac_plist = emit_macos_info_plist_fragment(&adaptive);
        assert!(mac_plist.contains("<key>LSUIElement</key>\n<true/>"));
        assert!(mac_plist.contains("<key>NSSupportsAutomaticTermination</key>\n<false/>"));

        let ios_plist = emit_ipados_visionos_info_plist_fragment(&adaptive);
        assert!(ios_plist.contains("<key>UIApplicationSupportsMultipleScenes</key>\n\t<true/>"));
        assert!(ios_plist.contains("<key>UISceneConfigurations</key>"));
        assert!(ios_plist.contains("<key>UIWindowSceneSessionRoleApplication</key>"));

        assert_eq!(
            emit_android_manifest_activity_attrs(&adaptive),
            "android:resizeableActivity=\"true\"\n\
             android:supportsPictureInPicture=\"true\"\n\
             android:configChanges=\"screenSize|smallestScreenSize|screenLayout|orientation\"\n"
        );

        // PiP alone MUST still emit android:resizeableActivity="true" for Android 8–11 compatibility.
        let pip_only = parse_app_scene_toml("[app_scene]\nsupports_pip = true\n").unwrap();
        assert_eq!(
            emit_android_manifest_activity_attrs(&pip_only),
            "android:resizeableActivity=\"true\"\n\
             android:supportsPictureInPicture=\"true\"\n\
             android:configChanges=\"screenSize|smallestScreenSize|screenLayout|orientation\"\n"
        );

        // Special characters (", \, <, &, Unicode) are safely JSON-escaped.
        let special_name = "NVE \"App\" <A&B> \\ 🚀";
        let ext_json = emit_web_extension_manifest_json(&adaptive, special_name).unwrap();
        let parsed: Value = serde_json::from_str(&ext_json).expect("valid manifest.json");
        assert_eq!(parsed["manifest_version"], 3);
        assert_eq!(parsed["name"], special_name);
        assert_eq!(parsed["version"], "0.1.0");
        assert_eq!(parsed["action"]["default_popup"], "popup.html");
        assert_eq!(parsed["background"]["service_worker"], "background.js");
        assert_eq!(parsed["background"]["type"], "module");

        let accessory = parse_app_scene_toml("[app_scene]\npresence = \"accessory\"\n").unwrap();
        assert!(emit_macos_info_plist_fragment(&accessory).contains("<true/>"));
        assert!(emit_ipados_visionos_info_plist_fragment(&accessory).contains("<false/>"));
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
    fn rejects_invalid_presence_versions_schemes_and_direct_struct_fields() {
        assert!(matches!(
            parse_app_scene_toml("[app_scene]\npresence = \"menubar\"\n"),
            Err(AppSceneManifestError::InvalidPresence(ref s)) if s == "menubar"
        ));
        assert!(matches!(
            parse_app_scene_toml("[app_scene]\npresense = \"adaptive\"\n"),
            Err(AppSceneManifestError::TomlParse(_))
        ));
        assert!(matches!(
            parse_app_scene_toml("[app_scene]\nsupports_pip = \"yes\"\n"),
            Err(AppSceneManifestError::TomlParse(_))
        ));

        for bad_path in [
            "../evil.html",
            "/abs.html",
            "https://evil.example/popup.html",
            "popup.html?x=1",
            "popup.html#frag",
            "C:popup.html",
        ] {
            let direct = AppSceneManifestConfig {
                extension_popup: bad_path.to_owned(),
                ..Default::default()
            };
            assert!(
                matches!(
                    emit_web_extension_manifest_json(&direct, "App"),
                    Err(AppSceneManifestError::InvalidField { field: "extension_popup", .. })
                ),
                "expected bad path '{bad_path}' to be rejected"
            );
        }

        for bad_ver in ["", "1.2.3.4.5", "65536.0", "1.2-beta", "1..2"] {
            let direct = AppSceneManifestConfig {
                extension_version: bad_ver.to_owned(),
                ..Default::default()
            };
            assert!(
                matches!(
                    emit_web_extension_manifest_json(&direct, "App"),
                    Err(AppSceneManifestError::InvalidField { field: "extension_version", .. })
                ),
                "expected bad version '{bad_ver}' to be rejected"
            );
        }

        assert!(matches!(
            emit_web_extension_manifest_json(&AppSceneManifestConfig::default(), "   "),
            Err(AppSceneManifestError::InvalidField { field: "app_name", .. })
        ));
    }
}
