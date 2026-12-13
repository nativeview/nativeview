//! Declarative `nativeview.toml` app manifest schema (`#[serde(deny_unknown_fields)]`) and
//! deterministic platform manifest emitters (macOS/iOS `Info.plist`, Apple entitlements,
//! Android `AndroidManifest.xml`, Windows `Package.appxmanifest`, and Web MV3 `manifest.json`).

/// Compiled macOS icon in `Contents/Resources`, referenced by `CFBundleIconFile`.
pub const MACOS_ICON_FILE: &str = "AppIcon.icns";
/// Android mipmap resource selected by the application's `android:icon`.
pub const ANDROID_LAUNCHER_ICON: &str = "nv_launcher";

mod assets;
mod build;
mod docs;
mod emit;
mod export;
mod linux;
mod permissions;
mod signing;
mod splash;
mod types;
mod ui;
mod validate;
mod windows;
#[cfg(test)]
mod permissions_tests;
#[cfg(test)]
mod splash_tests;
#[cfg(test)]
mod tests;

pub use assets::{AssetDeliveryMode, AssetsOverride, AssetsSection};
pub use build::{BuildSection, LinkMode, SizeProfileMode, WireMode};
pub use docs::DocsSection;
pub use export::{ExportSection, DEFAULT_EXPORT_SPEC_PATH};
pub use signing::{
    AndroidArtifactFormat, AndroidSigningSection, AppleNotarizeSection, AppleSigningSection,
    LinuxSignTool, LinuxSigningSection, SigningModeConfig, SigningSection, WindowsSignTool,
    WindowsSigningSection,
};
pub use splash::{
    inject_apple_smart_app_banner_html, inject_web_manifest_link, inject_web_splash_html,
    SplashHold, SplashSection, ANDROID_COLOR_BG, ANDROID_DEFAULT_THEME,
    ANDROID_DRAWABLE_ICON, ANDROID_DRAWABLE_LAYER, ANDROID_META_BACKGROUND,
    ANDROID_META_DARK_BACKGROUND, ANDROID_META_HOLD, ANDROID_META_IMAGE_WIDTH,
    ANDROID_SPLASH_THEME, ANDROID_STYLE_NAME, APPLE_PLIST_KEY_BACKGROUND,
    APPLE_PLIST_KEY_DARK_BACKGROUND, APPLE_PLIST_KEY_DARK_IMAGE, APPLE_PLIST_KEY_HOLD,
    APPLE_PLIST_KEY_IMAGE, APPLE_PLIST_KEY_IMAGE_WIDTH, DEFAULT_SPLASH_IMAGE_WIDTH,
    IOS_SPLASH_COLOR_NAME, IOS_SPLASH_IMAGE_NAME, MACOS_SPLASH_DARK_IMAGE_NAME,
    MAX_SPLASH_IMAGE_WIDTH, MIN_SPLASH_IMAGE_WIDTH, WEB_SPLASH_ELEMENT_ID, WEB_SPLASH_HOLD_ATTR,
    WEB_SPLASH_IMAGE_ID, WEB_SPLASH_STYLE_ID,
};
pub use linux::LinuxSection;
pub use types::{
    AndroidAppLink, AndroidFeature, AndroidPermission, AndroidSection, AndroidShell,
    AppPresenceConfig, AppSection, AppShellSection, AppleAppClipSection, AppleSection,
    EntitlementValue, ManifestAppInfo, ManifestError, NvManifest, WebExtensionSection, WebSection,
};
pub use ui::{
    RegistryTarget, UiSection, DEFAULT_UI_DIR, DEFAULT_UI_PRESET, DEFAULT_UI_PRIMITIVES,
};
pub use windows::{
    WindowsCapability, WindowsCapabilityKind, WindowsSection, DEFAULT_WINDOWS_MAX_VERSION_TESTED,
    DEFAULT_WINDOWS_MIN_VERSION, WINDOWS_LOGOS, WindowsArch,
};

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Deserialize;

pub(crate) use validate::{
    is_java_or_kotlin_keyword, merge_url_schemes, sanitize_android_package_id, to_pascal_case,
    validate_android_abi, validate_android_package_id, validate_app_id,
    validate_apple_app_store_id, validate_apple_team_id, validate_associated_domain,
    validate_artwork_path, validate_cargo_profile, validate_hex_rgb, validate_host_module_name,
    validate_non_empty_label, validate_rel_asset_path, validate_rel_path_inner,
    validate_sha256_cert_fingerprint, validate_shell_choice, validate_single_filename,
    validate_url_scheme,
};

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNvManifest {
    #[serde(default)]
    app: RawAppSection,
    #[serde(default)]
    build: build::RawBuildSection,
    #[serde(default)]
    assets: Option<assets::RawAssetsSection>,
    #[serde(default)]
    permissions: BTreeMap<String, permissions::RawPermission>,
    #[serde(default)]
    apple: RawAppleSection,
    #[serde(default)]
    android: RawAndroidSection,
    #[serde(default)]
    windows: windows::RawWindowsSection,
    #[serde(default)]
    linux: linux::RawLinuxSection,
    #[serde(default)]
    web: RawWebSection,
    #[serde(default)]
    export: Option<export::RawExportSection>,
    #[serde(default)]
    docs: Option<docs::RawDocsSection>,
    #[serde(default)]
    signing: Option<signing::RawSigningSection>,
    #[serde(default)]
    ui: Option<ui::RawUiSection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppShellSection {
    macos: Option<String>,
    linux: Option<String>,
    windows: Option<String>,
    android: Option<String>,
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
    icon: Option<String>,
    #[serde(default)]
    url_schemes: Vec<String>,
    #[serde(default)]
    splash: Option<splash::RawSplashSection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppleAppClipSection {
    name: Option<String>,
    id: Option<String>,
    executable: Option<String>,
    #[serde(default)]
    associated_domains: Vec<String>,
    invocation_url: Option<String>,
    package: Option<String>,
    #[serde(default)]
    no_default_features: bool,
    #[serde(default)]
    features: Vec<String>,
    #[serde(default)]
    ephemeral_notifications: bool,
    #[serde(default)]
    location_confirmation: bool,
    #[serde(default)]
    url_schemes: Vec<String>,
    #[serde(default)]
    entitlements: BTreeMap<String, EntitlementValue>,
    profile: Option<String>,
    modules: Option<Vec<String>>,
    #[serde(default)]
    assets: Option<assets::RawAssetsSection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppleSection {
    min_macos: Option<String>,
    min_ios: Option<String>,
    team_id: Option<String>,
    app_store_id: Option<String>,
    #[serde(default)]
    url_schemes: Vec<String>,
    #[serde(default)]
    associated_domains: Vec<String>,
    #[serde(default)]
    usage_descriptions: BTreeMap<String, String>,
    #[serde(default)]
    entitlements: BTreeMap<String, EntitlementValue>,
    #[serde(default)]
    app_clip: Option<RawAppleAppClipSection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAndroidAppLink {
    scheme: Option<String>,
    host: String,
    path_prefix: Option<String>,
    auto_verify: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAndroidSection {
    min_sdk: Option<u32>,
    target_sdk: Option<u32>,
    #[serde(default)]
    abis: Vec<String>,
    #[serde(default)]
    url_schemes: Vec<String>,
    #[serde(default)]
    app_links: Vec<RawAndroidAppLink>,
    #[serde(default)]
    sha256_cert_fingerprints: Vec<String>,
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

impl NvManifest {
    /// Parses and validates an `nativeview.toml` document string.
    pub fn parse_toml(src: &str) -> Result<Self, ManifestError> {
        let raw: RawNvManifest =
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
            macos: validate_shell_choice("app.shell.macos", raw.app.shell.macos, &["macos", "skia", "tui"])?,
            linux: validate_shell_choice("app.shell.linux", raw.app.shell.linux, &["gtk", "qt", "skia", "tui"])?,
            windows: validate_shell_choice("app.shell.windows", raw.app.shell.windows, &["windows", "skia", "tui"])?,
            android: raw.app.shell.android.as_deref().map(AndroidShell::parse).transpose()?,
        };
        let icon = raw
            .app
            .icon
            .as_deref()
            .map(|v| validate_artwork_path("app.icon", v))
            .transpose()?;
        let mut app_url_schemes = Vec::with_capacity(raw.app.url_schemes.len());
        for s in raw.app.url_schemes {
            app_url_schemes.push(validate_url_scheme("app.url_schemes", &s)?);
        }
        let splash = splash::parse_splash_section(raw.app.splash)?;

        let mut explicit_apple_schemes = Vec::with_capacity(raw.apple.url_schemes.len());
        for s in raw.apple.url_schemes {
            explicit_apple_schemes.push(validate_url_scheme("apple.url_schemes", &s)?);
        }
        let url_schemes = merge_url_schemes(&app_url_schemes, &explicit_apple_schemes);
        // `[permissions]` lowers first; the platform sections below override it.
        let lowered = permissions::lower_permissions(raw.permissions)?;
        let mut usage_descriptions = lowered.usage_descriptions.clone();
        for (k, v) in raw.apple.usage_descriptions {
            usage_descriptions.insert(
                validate_non_empty_label("apple.usage_descriptions", &k)?,
                validate_non_empty_label("apple.usage_descriptions", &v)?,
            );
        }
        let mut entitlements = lowered.entitlements.clone();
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
            // Absent boolean entitlements are not granted, so `false` removes the key, including
            // one `[permissions]` lowered (as `[windows.capabilities]` does).
            if matches!(validated_val, EntitlementValue::Bool(false)) {
                entitlements.remove(&key);
                continue;
            }
            if key == "keychain-access-groups" {
                match &validated_val {
                    EntitlementValue::Array(items) if !items.is_empty() => {}
                    _ => {
                        return Err(ManifestError::InvalidField {
                            field: "apple.entitlements",
                            reason: "`keychain-access-groups` must be a non-empty array of strings (e.g. [\"$(AppIdentifierPrefix)io.example.app\"])".to_owned(),
                        });
                    }
                }
            }
            if key == "com.apple.application-identifier"
                && !matches!(validated_val, EntitlementValue::String(_))
            {
                return Err(ManifestError::InvalidField {
                    field: "apple.entitlements",
                    reason: "`com.apple.application-identifier` must be a non-empty string (e.g. \"$(AppIdentifierPrefix)io.example.app\")".to_owned(),
                });
            }
            entitlements.insert(key, validated_val);
        }
        let team_id = raw
            .apple
            .team_id
            .as_deref()
            .map(|v| validate_apple_team_id("apple.team_id", v))
            .transpose()?;
        let app_store_id = raw
            .apple
            .app_store_id
            .as_deref()
            .map(|v| validate_apple_app_store_id("apple.app_store_id", v))
            .transpose()?;
        let mut associated_domains = Vec::with_capacity(raw.apple.associated_domains.len());
        for d in raw.apple.associated_domains {
            let clean = validate_associated_domain("apple.associated_domains", &d, None)?;
            if !associated_domains.contains(&clean) {
                associated_domains.push(clean);
            }
        }
        let assets_section = assets::parse_assets_section(raw.assets)?;
        let app_clip = match raw.apple.app_clip {
            Some(raw_clip) => {
                let clip_name = raw_clip
                    .name
                    .as_deref()
                    .map(|v| validate_non_empty_label("apple.app_clip.name", v))
                    .transpose()?;
                let clip_id = raw_clip
                    .id
                    .as_deref()
                    .map(|v| validate_app_id("apple.app_clip.id", v))
                    .transpose()?;
                if let (Some(parent_id), Some(cid)) = (id.as_deref(), clip_id.as_deref()) {
                    let prefix = format!("{parent_id}.");
                    if !cid.starts_with(&prefix) || cid.len() == prefix.len() {
                        return Err(ManifestError::InvalidField {
                            field: "apple.app_clip.id",
                            reason: format!(
                                "App Clip bundle ID '{cid}' must be a child of parent app ID '{parent_id}' (e.g. '{parent_id}.Clip')"
                            ),
                        });
                    }
                }
                let clip_exe = raw_clip
                    .executable
                    .as_deref()
                    .map(|v| validate_single_filename("apple.app_clip.executable", v))
                    .transpose()?;
                let mut clip_domains = Vec::with_capacity(raw_clip.associated_domains.len());
                for d in raw_clip.associated_domains {
                    let clean = validate_associated_domain(
                        "apple.app_clip.associated_domains",
                        &d,
                        Some("appclips"),
                    )?;
                    if !clip_domains.contains(&clean) {
                        clip_domains.push(clean);
                    }
                }
                let invocation_url = raw_clip
                    .invocation_url
                    .as_deref()
                    .map(|v| {
                        let clean = validate_non_empty_label("apple.app_clip.invocation_url", v)?;
                        if !(clean.starts_with("https://") || clean.starts_with("http://")) {
                            return Err(ManifestError::InvalidField {
                                field: "apple.app_clip.invocation_url",
                                reason: format!(
                                    "invalid invocation_url '{clean}' (must start with 'https://' or 'http://')"
                                ),
                            });
                        }
                        Ok(clean)
                    })
                    .transpose()?;
                let clip_package = raw_clip
                    .package
                    .as_deref()
                    .map(|v| validate_non_empty_label("apple.app_clip.package", v))
                    .transpose()?;
                let mut clip_features = Vec::with_capacity(raw_clip.features.len());
                for f in raw_clip.features {
                    let clean = validate_non_empty_label("apple.app_clip.features", &f)?;
                    if !clip_features.contains(&clean) {
                        clip_features.push(clean);
                    }
                }
                let mut clip_url_schemes = Vec::with_capacity(raw_clip.url_schemes.len());
                for s in raw_clip.url_schemes {
                    let clean = validate_url_scheme("apple.app_clip.url_schemes", &s)?;
                    if !clip_url_schemes.contains(&clean) {
                        clip_url_schemes.push(clean);
                    }
                }
                let mut clip_entitlements = BTreeMap::new();
                for (k, v) in raw_clip.entitlements {
                    let key = validate_non_empty_label("apple.app_clip.entitlements", &k)?;
                    let val = match v {
                        EntitlementValue::Bool(b) => EntitlementValue::Bool(b),
                        EntitlementValue::String(s) => EntitlementValue::String(
                            validate_non_empty_label("apple.app_clip.entitlements", &s)?,
                        ),
                        EntitlementValue::Array(items) => {
                            let mut clean = Vec::with_capacity(items.len());
                            for item in items {
                                clean.push(validate_non_empty_label(
                                    "apple.app_clip.entitlements",
                                    &item,
                                )?);
                            }
                            EntitlementValue::Array(clean)
                        }
                    };
                    if matches!(val, EntitlementValue::Bool(false)) {
                        clip_entitlements.remove(&key);
                        continue;
                    }
                    clip_entitlements.insert(key, val);
                }
                let clip_profile = raw_clip
                    .profile
                    .as_deref()
                    .map(|v| validate_cargo_profile("apple.app_clip.profile", v))
                    .transpose()?;
                let clip_modules = match raw_clip.modules {
                    Some(raw_mods) => {
                        let mut clean_mods = Vec::with_capacity(raw_mods.len());
                        for m in raw_mods {
                            let clean = validate_host_module_name("apple.app_clip.modules", &m)?;
                            if !clean_mods.contains(&clean) {
                                clean_mods.push(clean);
                            }
                        }
                        Some(clean_mods)
                    }
                    None => None,
                };
                let clip_assets =
                    assets::parse_app_clip_assets_override(raw_clip.assets, &assets_section)?;
                Some(AppleAppClipSection {
                    name: clip_name,
                    id: clip_id,
                    executable: clip_exe,
                    associated_domains: clip_domains,
                    invocation_url,
                    package: clip_package,
                    no_default_features: raw_clip.no_default_features,
                    features: clip_features,
                    ephemeral_notifications: raw_clip.ephemeral_notifications,
                    location_confirmation: raw_clip.location_confirmation,
                    url_schemes: clip_url_schemes,
                    entitlements: clip_entitlements,
                    profile: clip_profile,
                    modules: clip_modules,
                    assets: clip_assets,
                })
            }
            None => None,
        };
        let apple = AppleSection {
            min_macos: match raw.apple.min_macos.as_deref() {
                Some(v) => emit::validate_apple_version("apple.min_macos", v)?,
                None => "13.0".to_owned(),
            },
            min_ios: match raw.apple.min_ios.as_deref() {
                Some(v) => emit::validate_apple_version("apple.min_ios", v)?,
                None => "17.0".to_owned(),
            },
            min_ios_explicit: raw.apple.min_ios.is_some(),
            team_id,
            app_store_id,
            url_schemes,
            associated_domains,
            usage_descriptions,
            entitlements,
            app_clip,
        };

        let mut android_permissions = lowered.android_permissions.clone();
        for p in raw.android.permissions {
            android_permissions.insert(validate_non_empty_label("android.permissions", &p)?, None);
        }
        let permissions = android_permissions
            .into_iter()
            .map(|(name, max_sdk)| AndroidPermission { name, max_sdk })
            .collect();
        let min_sdk = raw.android.min_sdk.unwrap_or(24);
        let target_sdk = raw.android.target_sdk.unwrap_or(35);
        if min_sdk == 0 || target_sdk == 0 || min_sdk > target_sdk {
            return Err(ManifestError::InvalidField {
                field: "android.min_sdk",
                reason: format!("must satisfy 1 <= min_sdk ({min_sdk}) <= target_sdk ({target_sdk})"),
            });
        }
        let mut abis = Vec::with_capacity(raw.android.abis.len());
        for abi in raw.android.abis {
            let clean = validate_android_abi("android.abis", &abi)?;
            if !abis.contains(&clean) {
                abis.push(clean);
            }
        }
        let mut explicit_android_schemes = Vec::with_capacity(raw.android.url_schemes.len());
        for s in raw.android.url_schemes {
            explicit_android_schemes.push(validate_url_scheme("android.url_schemes", &s)?);
        }
        let android_url_schemes = merge_url_schemes(&app_url_schemes, &explicit_android_schemes);
        let mut app_links = Vec::with_capacity(raw.android.app_links.len());
        for link in raw.android.app_links {
            let scheme = match link.scheme.as_deref() {
                Some(s) => validate_url_scheme("android.app_links.scheme", s)?,
                None => "https".to_owned(),
            };
            let host = validate_non_empty_label("android.app_links.host", &link.host)?;
            if host.chars().any(char::is_whitespace) || host.contains('/') {
                return Err(ManifestError::InvalidField {
                    field: "android.app_links.host",
                    reason: format!("invalid host '{host}' (expected bare domain like 'nativeview.org')"),
                });
            }
            let path_prefix = match link.path_prefix.as_deref() {
                Some(p) => {
                    let clean = validate_non_empty_label("android.app_links.path_prefix", p)?;
                    if !clean.starts_with('/') || clean.chars().any(char::is_whitespace) {
                        return Err(ManifestError::InvalidField {
                            field: "android.app_links.path_prefix",
                            reason: format!(
                                "invalid path_prefix '{clean}' (must start with '/' and contain no whitespace)"
                            ),
                        });
                    }
                    Some(clean)
                }
                None => None,
            };
            app_links.push(AndroidAppLink {
                scheme,
                host,
                path_prefix,
                auto_verify: link.auto_verify.unwrap_or(true),
            });
        }
        let mut sha256_cert_fingerprints =
            Vec::with_capacity(raw.android.sha256_cert_fingerprints.len());
        for fp in raw.android.sha256_cert_fingerprints {
            let clean = validate_sha256_cert_fingerprint("android.sha256_cert_fingerprints", &fp)?;
            if !sha256_cert_fingerprints.contains(&clean) {
                sha256_cert_fingerprints.push(clean);
            }
        }
        let android = AndroidSection {
            min_sdk,
            target_sdk,
            abis,
            url_schemes: android_url_schemes,
            app_links,
            sha256_cert_fingerprints,
            permissions,
            features: lowered.android_feature_list(),
        };
        let windows_section =
            windows::parse_windows_section(raw.windows, lowered.windows_capabilities, &app_url_schemes)?;
        let linux_section = linux::parse_linux_section(raw.linux, &app_url_schemes)?;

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

        let build_section = build::parse_build_section(raw.build)?;
        let export_section = export::parse_export_section(raw.export)?;
        let docs_section = docs::parse_docs_section(raw.docs)?;
        let signing_section = signing::parse_signing_section(raw.signing)?;
        let ui_section = ui::parse_ui_section(raw.ui)?;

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
                icon,
                url_schemes: app_url_schemes,
                splash,
            },
            build: build_section,
            assets: assets_section,
            apple,
            android,
            windows: windows_section,
            linux: linux_section,
            web: WebSection { root: web_root, index: web_index, extension },
            export: export_section,
            docs: docs_section,
            signing: signing_section,
            ui: ui_section,
        })
    }

    /// Loads `nativeview.toml` from `path`.
    pub fn load_file(path: &Path) -> Result<Self, ManifestError> {
        let raw = fs::read_to_string(path)
            .map_err(|e| ManifestError::Io(format!("{}: {e}", path.display())))?;
        Self::parse_toml(&raw)
    }

    /// Resolves the effective `[assets]` configuration, applying `[apple.app_clip.assets]` when
    /// `app_clip` is `true`.
    #[must_use]
    pub fn resolved_assets(&self, app_clip: bool) -> AssetsSection {
        if app_clip {
            let overlay = self.apple.app_clip.as_ref().and_then(|c| c.assets.as_ref());
            self.assets.with_override(overlay)
        } else {
            self.assets.clone()
        }
    }

    /// The directory containing the app manifest and its relative artwork. A leaf
    /// `cdylib/` crate can inherit the enclosing app's manifest unless it has its own.
    #[must_use]
    pub fn app_dir_for(crate_dir: &Path) -> &Path {
        if crate_dir.file_name().and_then(|n| n.to_str()) == Some("cdylib")
            && !crate_dir.join("nativeview.toml").is_file()
            && let Some(parent) = crate_dir.parent()
            && parent.join("nativeview.toml").is_file()
        {
            return parent;
        }
        crate_dir
    }

    /// Loads the app's `nativeview.toml` if present, otherwise returns [`Self::default`].
    pub fn load_for_dir(manifest_dir: &Path) -> Result<Self, ManifestError> {
        let path = Self::app_dir_for(manifest_dir).join("nativeview.toml");
        if path.is_file() { Self::load_file(&path) } else { Ok(Self::default()) }
    }

    /// Resolved human-readable app display name (defaults to `info.package_name`).
    #[must_use]
    pub fn resolved_name(&self, info: &ManifestAppInfo) -> String {
        self.app.name.clone().unwrap_or_else(|| info.package_name.clone())
    }

    /// Resolved reverse-DNS app identifier (defaults to `io.github.nativeview.<sanitized_lib_name>`).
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
        format!("io.github.nativeview.{}", if compact.is_empty() { "app" } else { &compact })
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
    /// entitlements, non-standard `LSUIElement` presence, or Apple signing/provisioning config).
    #[must_use]
    pub fn requires_macos_app_bundle(&self) -> bool {
        !self.apple.usage_descriptions.is_empty()
            || !self.apple.entitlements.is_empty()
            || self.app.presence != AppPresenceConfig::Standard
            || self.signing.apple.provisioning_profile.is_some()
            || self.signing.apple.entitlements_file.is_some()
            || self.signing.apple.identity.is_some()
    }

    /// Emits a complete macOS XML `Info.plist`.
    #[must_use]
    pub fn emit_macos_info_plist(&self, info: &ManifestAppInfo, bundle_id_override: Option<&str>) -> String {
        emit::emit_macos_info_plist(self, info, bundle_id_override)
    }

    /// Emits a complete iOS/iPadOS XML `Info.plist` (including `NvIosSceneDelegate`).
    #[must_use]
    pub fn emit_ios_info_plist(&self, info: &ManifestAppInfo) -> String {
        emit::emit_ios_info_plist(self, info, false)
    }

    /// Emits an iOS Simulator `Info.plist` including the `nv://` pairing scheme and local-network usage description.
    #[must_use]
    pub fn emit_ios_sim_info_plist(&self, info: &ManifestAppInfo) -> String {
        emit::emit_ios_info_plist(self, info, true)
    }

    /// Emits an Apple entitlements XML plist when `[apple.entitlements]` is non-empty,
    /// expanding `$(AppIdentifierPrefix)` / `$(TeamIdentifierPrefix)` if a team ID is configured.
    #[must_use]
    pub fn emit_apple_entitlements_plist(&self) -> Option<String> {
        let team = self.signing.apple.team_id.as_deref().or(self.apple.team_id.as_deref());
        emit::emit_apple_entitlements_plist(self, false, team)
    }

    /// Emits an Apple entitlements XML plist with an explicit Apple Team ID for expanding
    /// `$(AppIdentifierPrefix)` / `$(TeamIdentifierPrefix)` placeholders (e.g. for macOS Data
    /// Protection Keychain `com.apple.application-identifier` and `keychain-access-groups`).
    #[must_use]
    pub fn emit_apple_entitlements_plist_with_team(&self, team_id: Option<&str>) -> Option<String> {
        let team = team_id
            .or(self.signing.apple.team_id.as_deref())
            .or(self.apple.team_id.as_deref());
        emit::emit_apple_entitlements_plist(self, false, team)
    }

    /// Emits iOS-compatible Apple entitlements (omitting macOS App Sandbox-only `com.apple.security.*`
    /// and macOS-only `com.apple.application-identifier` keys).
    #[must_use]
    pub fn emit_ios_entitlements_plist(&self) -> Option<String> {
        let team = self.signing.apple.team_id.as_deref().or(self.apple.team_id.as_deref());
        emit::emit_apple_entitlements_plist(self, true, team)
    }

    /// Emits iOS-compatible Apple entitlements with an explicit Apple Team ID for prefix expansion.
    #[must_use]
    pub fn emit_ios_entitlements_plist_with_team(&self, team_id: Option<&str>) -> Option<String> {
        let team = team_id
            .or(self.signing.apple.team_id.as_deref())
            .or(self.apple.team_id.as_deref());
        emit::emit_apple_entitlements_plist(self, true, team)
    }

    /// Resolved iOS App Clip display name (defaults to parent app display name).
    #[must_use]
    pub fn resolved_app_clip_name(&self, info: &ManifestAppInfo) -> String {
        self.apple
            .app_clip
            .as_ref()
            .and_then(|c| c.name.clone())
            .unwrap_or_else(|| self.resolved_name(info))
    }

    /// Resolved iOS App Clip bundle ID (defaults to `<parent_bundle_id>.Clip`).
    #[must_use]
    pub fn resolved_app_clip_id(&self, info: &ManifestAppInfo) -> String {
        self.apple
            .app_clip
            .as_ref()
            .and_then(|c| c.id.clone())
            .unwrap_or_else(|| format!("{}.Clip", self.resolved_id(info)))
    }

    /// Resolved iOS App Clip executable name (defaults to `<parent_executable>Clip`).
    #[must_use]
    pub fn resolved_app_clip_executable(&self, info: &ManifestAppInfo) -> String {
        self.apple
            .app_clip
            .as_ref()
            .and_then(|c| c.executable.clone())
            .unwrap_or_else(|| format!("{}Clip", self.resolved_executable(info)))
    }

    /// Emits a complete iOS App Clip XML `Info.plist` (including `NSAppClip` and `NvIosSceneDelegate`).
    #[must_use]
    pub fn emit_ios_app_clip_info_plist(&self, info: &ManifestAppInfo) -> Option<String> {
        emit::emit_ios_app_clip_info_plist(self, info, false)
    }

    /// Emits an iOS Simulator App Clip XML `Info.plist`.
    #[must_use]
    pub fn emit_ios_app_clip_sim_info_plist(&self, info: &ManifestAppInfo) -> Option<String> {
        emit::emit_ios_app_clip_info_plist(self, info, true)
    }

    /// Emits iOS App Clip `.entitlements` XML including `com.apple.developer.parent-application-identifiers`
    /// and `com.apple.developer.associated-domains`, expanding `$(AppIdentifierPrefix)` with the
    /// resolved team ID (used by direct `codesign --entitlements` flows such as iOS Simulator).
    #[must_use]
    pub fn emit_ios_app_clip_entitlements_plist_with_team(
        &self,
        info: &ManifestAppInfo,
        team_id: Option<&str>,
    ) -> Option<String> {
        let team = team_id
            .or(self.signing.apple.team_id.as_deref())
            .or(self.apple.team_id.as_deref());
        emit::emit_ios_app_clip_entitlements_plist(self, info, team)
    }

    /// Emits iOS App Clip `.entitlements` XML for Xcode projects (`.xcodeproj` / `xcodebuild`),
    /// preserving `$(AppIdentifierPrefix)` verbatim as required by Xcode's App Clip entitlements
    /// validation and automatic provisioning.
    #[must_use]
    pub fn emit_ios_app_clip_entitlements_plist_for_xcode(
        &self,
        info: &ManifestAppInfo,
    ) -> Option<String> {
        emit::emit_ios_app_clip_entitlements_plist(self, info, None)
    }

    /// Emits `.well-known/apple-app-site-association` JSON when `[apple.app_clip]` or
    /// `applinks:` associated domains are configured and a team ID is available.
    #[must_use]
    pub fn emit_apple_app_site_association(
        &self,
        info: &ManifestAppInfo,
        team_id: Option<&str>,
    ) -> Option<String> {
        let team = team_id
            .or(self.signing.apple.team_id.as_deref())
            .or(self.apple.team_id.as_deref())?;
        emit::emit_apple_app_site_association(self, info, team)
    }

    /// Emits a Safari Smart App Banner `<meta name="apple-itunes-app" ...>` tag when
    /// `[apple].app_store_id` is configured (including App Clip metadata when `[apple.app_clip]`
    /// is also present).
    #[must_use]
    pub fn emit_apple_smart_app_banner_meta(&self, info: &ManifestAppInfo) -> Option<String> {
        emit::emit_apple_smart_app_banner_meta(self, info)
    }

    /// Emits `.well-known/assetlinks.json` when both `[[android.app_links]]` and
    /// `[android].sha256_cert_fingerprints` are configured.
    #[must_use]
    pub fn emit_android_asset_links(&self, info: &ManifestAppInfo) -> Option<String> {
        emit::emit_android_asset_links(self, info)
    }

    /// Resolved Android `applicationId` / Java & Kotlin package identifier.
    ///
    /// Strictly validates explicit `[app].id` (requires `>= 2` dot-separated segments, each starting
    /// with `[A-Za-z]` and avoiding Java/Kotlin keywords) and sanitizes fallback `lib_name` segments.
    pub fn resolved_android_id(&self, info: &ManifestAppInfo) -> Result<String, ManifestError> {
        if let Some(explicit) = &self.app.id {
            return validate_android_package_id(explicit);
        }
        let fallback = sanitize_android_package_id(&self.resolved_id(info));
        validate_android_package_id(&fallback)
    }

    /// Emits a complete Android `AndroidManifest.xml` (Compose / AGP form).
    #[must_use]
    pub fn emit_android_manifest_xml(&self, info: &ManifestAppInfo) -> String {
        emit::emit_android_manifest_xml(self, info, AndroidShell::Compose)
    }

    /// Emits a complete Android `AndroidManifest.xml` tailored for `view` (`aapt2`) or `compose` (AGP).
    #[must_use]
    pub fn emit_android_manifest_xml_for(&self, info: &ManifestAppInfo, shell: AndroidShell) -> String {
        emit::emit_android_manifest_xml(self, info, shell)
    }

    /// Emits a complete MSIX `Package.appxmanifest` for a full-trust desktop app whose entry
    /// executable inside the package is `executable` (e.g. `"nativeview-windows-shell.exe"`),
    /// built for `arch`. Capabilities come from `[permissions]` plus `[windows.capabilities]`;
    /// logos are the [`WINDOWS_LOGOS`] files.
    #[must_use]
    pub fn emit_windows_appxmanifest(
        &self,
        info: &ManifestAppInfo,
        executable: &str,
        arch: WindowsArch,
    ) -> String {
        windows::emit_windows_appxmanifest(self, info, executable, arch)
    }

    /// Emits a freedesktop `.desktop` entry file for Linux desktop / AppImage packaging.
    #[must_use]
    pub fn emit_linux_desktop_entry(
        &self,
        info: &ManifestAppInfo,
        executable: &str,
        icon_name: &str,
    ) -> String {
        linux::emit_linux_desktop_entry(self, info, executable, icon_name)
    }

    /// Emits a Manifest V3 browser extension `manifest.json` (always including `'wasm-unsafe-eval'` CSP).
    pub fn emit_web_mv3_manifest_json(&self, info: &ManifestAppInfo) -> Result<String, ManifestError> {
        emit::emit_web_mv3_manifest_json(self, info)
    }

    /// Emits a Web App (PWA) `manifest.webmanifest` JSON document, including `background_color`
    /// and `theme_color` when `[app.splash]` is configured.
    pub fn emit_web_pwa_manifest_json(&self, info: &ManifestAppInfo) -> Result<String, ManifestError> {
        emit::emit_web_pwa_manifest_json(self, info)
    }
}
