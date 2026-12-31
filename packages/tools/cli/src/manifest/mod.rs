//! Declarative `nativeview.toml` app manifest schema (`#[serde(deny_unknown_fields)]`) and
//! deterministic platform manifest emitters (macOS/iOS `Info.plist`, Apple entitlements,
//! Android `AndroidManifest.xml`, Windows `AppxManifest.xml`, and Web MV3 `manifest.json`).

/// Compiled macOS icon in `Contents/Resources`, referenced by `CFBundleIconFile`.
pub const MACOS_ICON_FILE: &str = "AppIcon.icns";
/// Android mipmap resource selected by the application's `android:icon`.
pub const ANDROID_LAUNCHER_ICON: &str = "nv_launcher";

mod assets;
mod build;
mod deploy;
mod docs;
mod emit;
mod export;
mod linux;
mod package;
mod parse;
mod permissions;
pub use permissions::{Capability, ModulePermission, PermissionPlatforms, CAPABILITIES};
mod signing;
mod splash;
mod types;
mod ui;
mod updater;
mod validate;
mod web;
mod windows;
#[cfg(test)]
mod release_tests;
#[cfg(test)]
mod tests;

pub use assets::{AssetDeliveryMode, AssetsOverride, AssetsSection};
pub use build::{BuildSection, LinkMode, SizeProfileMode, WireMode};
pub use deploy::{
    AppleDeploySection, DeployChannel, DeploySection, GithubDeploySection,
    GooglePlayDeploySection, MicrosoftStoreDeploySection, S3DeploySection,
    DEFAULT_GITHUB_TAG_PREFIX, DEFAULT_GOOGLE_PLAY_TRACK,
};
pub use docs::DocsSection;
pub use export::{ExportSection, DEFAULT_EXPORT_SPEC_PATH};
pub use package::{
    AndroidPackageSection, IosExportMethod, IosPackageSection, LinuxPackageSection,
    MacosPackageSection, PackageSection, WebPackageSection, WebSwStrategy,
    WindowsInstallerScope, WindowsInstallerTool, WindowsPackageSection,
};
pub use updater::{
    AndroidUpdaterDistribution, AndroidUpdaterSection, UpdaterOtaSection, UpdaterSection,
    DEFAULT_OTA_MAX_BOOT_ATTEMPTS, DEFAULT_UPDATER_CHANNEL,
};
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
    AppPresenceConfig, AppSection, AppShellSection, AppleAppClipSection, AppleDmgSection,
    AppleSection, EntitlementValue, ManifestAppInfo, ManifestError, NvManifest, PrivacyScreenMode,
    StorageSection, ANDROID_META_PRIVACY_SCREEN, APPLE_PLIST_KEY_AUTO_INSTALL_FROM_DMG,
    APPLE_PLIST_KEY_DISABLE_FRAME0_CACHE, APPLE_PLIST_KEY_PRIVACY_SCREEN,
    APPLE_PLIST_KEY_STORAGE_EXCLUDE_FROM_BACKUP, MAX_ANDROID_VERSION_CODE,
};
pub use web::{
    infer_pwa_icon_mime, BuildStdMode, WebEngine, WebExtensionSection, WebFontSpec,
    WebImagesSection, WebPwaDisplay, WebPwaIcon, WebPwaSection, WebPwaServiceWorker, WebSection,
};
pub use ui::{
    CopiedItemKind, CopiedItemOrigin, RegistryTarget, UiSection, DEFAULT_UI_DIR,
    DEFAULT_UI_PRESET, DEFAULT_UI_PRIMITIVES,
};
pub use windows::{
    WindowsCapability, WindowsCapabilityKind, WindowsSection, DEFAULT_WINDOWS_MAX_VERSION_TESTED,
    DEFAULT_WINDOWS_MIN_VERSION, WINDOWS_LOGOS, WindowsArch,
};

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;


#[cfg(test)]
use validate::validate_android_package_id;
pub(crate) use validate::{
    is_java_or_kotlin_keyword, merge_url_schemes, resolve_apple_export_compliance,
    sanitize_android_package_id, to_pascal_case, validate_android_abi, validate_app_id,
    validate_apple_app_store_id, validate_apple_team_id,
    validate_associated_domain, validate_artwork_path, validate_cargo_profile, validate_hex_rgb,
    validate_host_module_name, validate_non_empty_label, validate_rel_asset_path,
    validate_rel_path_inner, validate_sha256_cert_fingerprint, validate_shell_choice,
    validate_single_filename, validate_url_scheme,
};

impl NvManifest {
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
        Self::load_for_app(manifest_dir, &[])
    }

    /// Loads the app's `nativeview.toml` (an absent file reads as empty) and lowers
    /// `module_permissions` (the `[permissions]` entries its linked modules declare) with their
    /// default reasons wherever `[permissions]` does not set the key itself.
    pub fn load_for_app(
        manifest_dir: &Path,
        module_permissions: &[ModulePermission],
    ) -> Result<Self, ManifestError> {
        let path = Self::app_dir_for(manifest_dir).join("nativeview.toml");
        let src = if path.is_file() {
            fs::read_to_string(&path).map_err(|e| ManifestError::Io(format!("{}: {e}", path.display())))?
        } else {
            String::new()
        };
        Self::parse_toml_with_module_permissions(&src, module_permissions)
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

    /// Resolved Android `versionCode` (explicit `[android].version_code` or deterministic SemVer mapping).
    pub fn resolved_android_version_code(&self, info: &ManifestAppInfo) -> Result<u32, ManifestError> {
        self.android.resolved_version_code(info)
    }

    /// Resolved Apple `NativeStorage` iCloud backup exclusion policy (`[app]` or `[storage]`).
    #[must_use]
    pub const fn resolved_storage_exclude_from_backup(&self) -> bool {
        self.app.exclude_from_backup || self.storage.exclude_from_backup
    }

    /// Resolved iOS TestFlight internal-testing-only export flag (`[apple]`, `[ios]`, or `[package.ios]`).
    #[must_use]
    pub const fn resolved_testflight_internal_only(&self) -> bool {
        self.apple.testflight_internal_only || self.package.ios.testflight_internal_only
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
}
