//! Typed schema structs, enums, and error types for validated `nativeview.toml` manifests.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Deserialize;

use super::{
    AndroidUpdaterSection, AssetsOverride, AssetsSection, BuildSection, DeploySection, DocsSection,
    ExportSection, PackageSection, SigningSection, UiSection, UpdaterSection, WebSection,
};

/// Cargo package metadata passed to platform manifest emitters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestAppInfo {
    /// Cargo package name.
    pub package_name: String,
    /// SemVer package version string.
    pub package_version: String,
    /// Rust library identifier (`-` normalized to `_`).
    pub lib_name: String,
}

impl ManifestAppInfo {
    /// Creates a [`ManifestAppInfo`] from package name, version, and library identifier.
    pub fn new(
        package_name: impl Into<String>,
        package_version: impl Into<String>,
        lib_name: impl Into<String>,
    ) -> Self {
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
    /// Parses a `[app].presence` string (`"standard"`, `"accessory"`, or `"adaptive"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        match raw {
            "standard" => Ok(Self::Standard),
            "accessory" => Ok(Self::Accessory),
            "adaptive" => Ok(Self::Adaptive),
            other => Err(ManifestError::InvalidField {
                field: "app.presence",
                reason: format!(
                    "invalid value '{other}' (expected \"standard\", \"accessory\", or \"adaptive\")"
                ),
            }),
        }
    }

    /// Returns the canonical lowercase string spelling of this presence mode.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Accessory => "accessory",
            Self::Adaptive => "adaptive",
        }
    }

    /// Returns `true` when macOS `Info.plist` must set `LSUIElement = true`.
    #[must_use]
    pub const fn requires_macos_ls_ui_element(self) -> bool {
        matches!(self, Self::Accessory | Self::Adaptive)
    }
}

/// Typed Apple entitlement plist value (`Bool`, `String`, or `Array<String>`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum EntitlementValue {
    /// Boolean entitlement flag.
    Bool(bool),
    /// Single string entitlement value.
    String(String),
    /// List of string entitlement values.
    Array(Vec<String>),
}

/// Android host shell backend declared in `[app.shell].android`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum AndroidShell {
    /// Zero-Gradle native Android View host (`hosts/android-shell`).
    #[default]
    View,
    /// Jetpack Compose host (`packages/backends/compose` + `packages/packs/standard-android`).
    Compose,
}

impl AndroidShell {
    /// Parses an `[app.shell].android` value (`"view"` or `"compose"`).
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("view") {
            Ok(Self::View)
        } else if trimmed.eq_ignore_ascii_case("compose") {
            Ok(Self::Compose)
        } else {
            Err(ManifestError::InvalidField {
                field: "app.shell.android",
                reason: format!("invalid shell '{raw}' (expected one of: view, compose)"),
            })
        }
    }

    /// Returns the canonical lowercase name of this Android shell backend.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Compose => "compose",
        }
    }
}

/// Optional per-OS default host shell overrides (`[app.shell]`).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AppShellSection {
    /// Default macOS host shell (e.g. `"macos"`, `"skia"`, or `"tui"`).
    pub macos: Option<String>,
    /// Default Linux host shell (e.g. `"gtk"`, `"qt"`, `"skia"`, or `"tui"`).
    pub linux: Option<String>,
    /// Default Windows host shell (e.g. `"windows"`, `"skia"`, or `"tui"`).
    pub windows: Option<String>,
    /// Default Android host shell (`View` or `Compose`).
    pub android: Option<AndroidShell>,
}

/// `[app]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSection {
    /// Human-readable application display name.
    pub name: Option<String>,
    /// Reverse-DNS bundle / application identifier (e.g. `"org.nativeview.demo"`).
    pub id: Option<String>,
    /// Optional executable binary name override.
    pub executable: Option<String>,
    /// Desktop process presence mode (`Standard`, `Accessory`, or `Adaptive`).
    pub presence: AppPresenceConfig,
    /// Optional default desktop window logical width in points.
    pub width: Option<u32>,
    /// Optional default desktop window logical height in points.
    pub height: Option<u32>,
    /// Enables multi-window / multi-scene support on desktop & iPadOS.
    pub multi_scene: bool,
    /// Enables Picture-in-Picture background playback metadata on Apple/Android.
    pub pip: bool,
    /// Per-OS default host shell overrides.
    pub shell: AppShellSection,
    /// Optional relative icon asset path (`.svg` or `.png`).
    pub icon: Option<String>,
    /// Cross-platform custom URL schemes lowered into Apple, Android, Windows, and Linux manifests.
    pub url_schemes: Vec<String>,
    /// Optional declarative OS splash screen configuration (`[app.splash]`).
    pub splash: Option<super::SplashSection>,
    /// Soft keyboard presentation mode (`auto`, `overlay`, or `resize`).
    pub keyboard_mode: nativeview_abi::KeyboardMode,
    /// Enables persisted Frame-0 fast-launch cache (default `true`; `false` emits `NvDisableFrame0Cache`).
    pub frame0_cache: bool,
    /// Enables OS app-switcher privacy protection (default `Off`).
    ///
    /// - `false` / `"off"`: disabled.
    /// - `true` / `"secure"`: iOS app-switcher privacy veil; Android `FLAG_SECURE` (hides Recents and blocks screen capture).
    /// - `"recents"`: iOS app-switcher privacy veil; Android 13+ (API 33+) `Activity.setRecentsScreenshotEnabled(false)`
    ///   with `FLAG_SECURE` fallback on API < 33 (hides Recents snapshots while keeping foreground screenshots working).
    pub privacy_screen: PrivacyScreenMode,
    /// Excludes Apple file-backed `NativeStorage` from iCloud/iTunes backups (default `false`).
    pub exclude_from_backup: bool,
}

impl Default for AppSection {
    fn default() -> Self {
        Self {
            name: None,
            id: None,
            executable: None,
            presence: AppPresenceConfig::default(),
            width: None,
            height: None,
            multi_scene: false,
            pip: false,
            shell: AppShellSection::default(),
            icon: None,
            url_schemes: Vec::new(),
            splash: None,
            keyboard_mode: nativeview_abi::KeyboardMode::Auto,
            frame0_cache: true,
            privacy_screen: PrivacyScreenMode::Off,
            exclude_from_backup: false,
        }
    }
}

/// Cross-platform app-switcher / screen-capture privacy mode (`[app].privacy_screen`).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyScreenMode {
    /// No privacy veil or recents screenshot restriction.
    #[default]
    Off,
    /// Full privacy protection: iOS app-switcher veil, Android `FLAG_SECURE` on all API levels.
    Secure,
    /// App-switcher / task-snapshot privacy: iOS app-switcher veil, Android 13+
    /// `Activity.setRecentsScreenshotEnabled(false)` (`FLAG_SECURE` fallback on API < 33).
    Recents,
}

impl PrivacyScreenMode {
    /// Returns `true` when any privacy mode (`Secure` or `Recents`) is enabled.
    #[must_use]
    pub const fn is_enabled(self) -> bool {
        !matches!(self, Self::Off)
    }

    /// Returns the Android `<meta-data>` value for [`ANDROID_META_PRIVACY_SCREEN`], if enabled.
    #[must_use]
    pub const fn android_meta_value(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::Secure => Some("true"),
            Self::Recents => Some("recents"),
        }
    }
}

/// `[storage]` section of `nativeview.toml`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct StorageSection {
    /// Excludes Apple file-backed `NativeStorage` from iCloud/iTunes backups (default `false`).
    pub exclude_from_backup: bool,
}

/// `Info.plist` boolean key disabling the Apple Frame-0 snapshot cache (`[app].frame0_cache = false`).
pub const APPLE_PLIST_KEY_DISABLE_FRAME0_CACHE: &str = "NvDisableFrame0Cache";
/// `Info.plist` boolean key enabling the iOS app-switcher privacy veil (`[app].privacy_screen = true`).
pub const APPLE_PLIST_KEY_PRIVACY_SCREEN: &str = "NvPrivacyScreen";
/// `Info.plist` boolean key excluding Apple `NativeStorage` from iCloud backups (`exclude_from_backup = true`).
pub const APPLE_PLIST_KEY_STORAGE_EXCLUDE_FROM_BACKUP: &str = "NvStorageExcludeFromBackup";
/// Android `<meta-data>` key enabling `WindowManager.LayoutParams.FLAG_SECURE` (`[app].privacy_screen = true`).
pub const ANDROID_META_PRIVACY_SCREEN: &str = "io.github.nativeview.PRIVACY_SCREEN";

/// `Info.plist` boolean key enabling passwordless self-install to `/Applications` when launched from a `.dmg`.
pub const APPLE_PLIST_KEY_AUTO_INSTALL_FROM_DMG: &str = "NvAutoInstallFromDMG";

/// Optional `[apple.dmg]` section of `nativeview.toml` configuring macOS `.dmg` packaging.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppleDmgSection {
    /// Optional mounted disk-image volume name (defaults to the resolved app display name).
    pub volume_name: Option<String>,
    /// Optional relative path to a custom DMG background image (`.png` or `.tiff`).
    pub background: Option<String>,
    /// When `true` (default), sets `NvAutoInstallFromDMG = true` in the packaged `.app`
    /// `Info.plist` so double-clicking the app from the mounted `.dmg` automatically copies
    /// it into `/Applications` (or `~/Applications`), relaunches it, and ejects the `.dmg`.
    pub auto_install: bool,
}

impl Default for AppleDmgSection {
    fn default() -> Self {
        Self { volume_name: None, background: None, auto_install: true }
    }
}

impl AppSection {
    /// Declared source files in role order (icon, light splash, dark splash).
    /// Paths are relative to the directory containing the app manifest.
    #[must_use]
    pub fn artwork_paths(&self) -> [Option<&str>; 3] {
        let splash = self.splash.as_ref();
        [
            self.icon.as_deref(),
            splash.and_then(|s| s.image.as_deref()),
            splash.and_then(|s| s.dark_image.as_deref()),
        ]
    }

    /// Whether a build needs platform resources for an icon or a launch screen.
    #[must_use]
    pub fn has_package_artwork(&self) -> bool {
        self.icon.is_some() || self.splash.is_some()
    }
}

/// `[apple.app_clip]` section of `nativeview.toml` configuring an iOS App Clip target.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct AppleAppClipSection {
    /// Optional App Clip display name (defaults to parent `[app].name`).
    pub name: Option<String>,
    /// Optional App Clip bundle ID (defaults to `<parent_bundle_id>.Clip`).
    pub id: Option<String>,
    /// Optional App Clip executable name (defaults to `<parent_executable>Clip`).
    pub executable: Option<String>,
    /// Associated domains for the App Clip (e.g. `["appclips:example.com"]`).
    pub associated_domains: Vec<String>,
    /// Optional default invocation URL used for `_XCAppClipURL` in Xcode & `nv run --app-clip`.
    pub invocation_url: Option<String>,
    /// Optional Cargo package override for a separate App Clip crate.
    pub package: Option<String>,
    /// Disable default Cargo features when compiling the App Clip cdylib.
    pub no_default_features: bool,
    /// Extra Cargo features enabled when compiling the App Clip cdylib.
    pub features: Vec<String>,
    /// `NSAppClipRequestEphemeralUserNotification` (default `false`).
    pub ephemeral_notifications: bool,
    /// `NSAppClipRequestLocationConfirmation` (default `false`).
    pub location_confirmation: bool,
    /// Optional custom URL schemes registered in the App Clip `Info.plist`.
    pub url_schemes: Vec<String>,
    /// Extra Apple entitlements for the App Clip (merged with parent-application-identifiers & associated-domains).
    pub entitlements: BTreeMap<String, EntitlementValue>,
    /// Optional Cargo profile name used when building the App Clip cdylib in release builds (e.g. `"clip"`).
    pub profile: Option<String>,
    /// Optional subset of NV host CMake modules for the App Clip host shell.
    pub modules: Option<Vec<String>>,
    /// Optional `[apple.app_clip.assets]` override layered over `[assets]` for `--app-clip` builds.
    pub assets: Option<AssetsOverride>,
}
/// `[apple]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppleSection {
    /// Minimum macOS deployment target (default `"13.0"`).
    pub min_macos: String,
    /// Minimum iOS deployment target (default `"17.0"`).
    pub min_ios: String,
    /// `true` when `[apple].min_ios` was explicitly set in `nativeview.toml`.
    pub min_ios_explicit: bool,
    /// Optional 10-character Apple Developer Team ID (`DEVELOPMENT_TEAM`) for physical iOS signing.
    pub team_id: Option<String>,
    /// Optional numeric Apple App Store ID (e.g. `"1234567890"`) for Safari Smart App Banner emission.
    pub app_store_id: Option<String>,
    /// Custom URL schemes registered in `CFBundleURLTypes`.
    pub url_schemes: Vec<String>,
    /// Associated domains emitted into `com.apple.developer.associated-domains` on iOS (e.g. `applinks:example.com`).
    pub associated_domains: Vec<String>,
    /// Privacy usage description keys (e.g. `NSCameraUsageDescription`) emitted to `Info.plist`.
    pub usage_descriptions: BTreeMap<String, String>,
    /// Usage description keys explicitly declared under `[apple.usage_descriptions]` (preserved by pruning).
    pub explicit_usage_descriptions: BTreeSet<String>,
    /// Key-value entries emitted to the Apple `.entitlements` plist.
    pub entitlements: BTreeMap<String, EntitlementValue>,
    /// Entitlement keys explicitly declared under `[apple.entitlements]` (preserved by pruning).
    pub explicit_entitlements: BTreeSet<String>,
    /// App Store export compliance declaration (`ITSAppUsesNonExemptEncryption`).
    ///
    /// Defaults to `false` so automated TestFlight and App Store Connect uploads clear the
    /// export compliance prompt without manual intervention. Set to `true` (optionally with
    /// `export_compliance_code`) only if the app implements or bundles non-exempt encryption.
    pub uses_non_exempt_encryption: bool,
    /// Optional App Store Connect export compliance code (`ITSEncryptionExportComplianceCode`),
    /// used alongside `uses_non_exempt_encryption = true` to bypass manual compliance prompts
    /// after registering encryption documentation with Apple.
    pub export_compliance_code: Option<String>,
    /// When `true`, emits `testFlightInternalTestingOnly = true` in `ExportOptions.plist` for
    /// App Store Connect / TestFlight exports (default `false`).
    pub testflight_internal_only: bool,
    /// Optional `[apple.dmg]` disk-image packaging configuration.
    pub dmg: Option<AppleDmgSection>,
    /// Optional iOS App Clip target configuration (`[apple.app_clip]`).
    pub app_clip: Option<AppleAppClipSection>,
}

impl Default for AppleSection {
    fn default() -> Self {
        Self {
            min_macos: "13.0".to_owned(),
            min_ios: "17.0".to_owned(),
            min_ios_explicit: false,
            team_id: None,
            app_store_id: None,
            url_schemes: Vec::new(),
            associated_domains: Vec::new(),
            usage_descriptions: BTreeMap::new(),
            explicit_usage_descriptions: BTreeSet::new(),
            entitlements: BTreeMap::new(),
            explicit_entitlements: BTreeSet::new(),
            uses_non_exempt_encryption: false,
            export_compliance_code: None,
            testflight_internal_only: false,
            dmg: None,
            app_clip: None,
        }
    }
}

impl AppleSection {
    /// Minimum iOS deployment target for React Native `rn-pkg` exports: defaults to `"16.0"`
    /// (matching `NativeViewReactNative.podspec` and `Package.swift` `.iOS(.v16)`) unless
    /// `[apple].min_ios` was explicitly set.
    pub fn resolved_rn_min_ios(&self) -> &str {
        if self.min_ios_explicit { &self.min_ios } else { "16.0" }
    }

    /// Minimum iOS deployment target for NitroUI `nitro-ui-pkg` exports: defaults to `"16.0"`
    /// (matching NitroUI 0.6.1 `.nitro/app/Package.swift`), and clamps any explicit `[apple].min_ios`
    /// above `16.0` to `"16.0"` so SwiftPM's `NitroUIApp` (`[.iOS(.v16)]`) accepts the package.
    pub fn resolved_nitro_min_ios(&self) -> &str {
        if self.min_ios_explicit {
            let mut parts = self.min_ios.split('.');
            let major = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(16);
            let minor = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            let patch = parts.next().and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            if (major, minor, patch) <= (16, 0, 0) {
                return &self.min_ios;
            }
        }
        "16.0"
    }
}

/// One Android App Link entry (`[[android.app_links]]`) emitted as an `<intent-filter>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidAppLink {
    /// URI scheme (typically `"https"` or `"http"`).
    pub scheme: String,
    /// Verified host domain (e.g. `"nativeview.org"`).
    pub host: String,
    /// Optional path prefix filter (e.g. `"/docs"`).
    pub path_prefix: Option<String>,
    /// Whether `android:autoVerify="true"` is emitted on the `<intent-filter>` (default `true`).
    pub auto_verify: bool,
}

/// `[android]` section of `nativeview.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidSection {
    /// Minimum Android API level (`minSdk`, default `24`).
    pub min_sdk: u32,
    /// Target Android API level (`targetSdk`, default `35`).
    pub target_sdk: u32,
    /// Optional explicit Android `versionCode` (>= 1); derived deterministically from SemVer when omitted.
    pub version_code: Option<u32>,
    /// Target Android ABIs (empty = default `["arm64-v8a"]`).
    pub abis: Vec<String>,
    /// Custom URL schemes registered as VIEW/DEFAULT/BROWSABLE `<intent-filter>` entries.
    pub url_schemes: Vec<String>,
    /// Verified HTTPS Android App Links (`[[android.app_links]]`).
    pub app_links: Vec<AndroidAppLink>,
    /// SHA-256 signing certificate fingerprints (colon-separated uppercase hex) for `.well-known/assetlinks.json`.
    pub sha256_cert_fingerprints: Vec<String>,
    /// `<uses-permission>` entries emitted into `AndroidManifest.xml`, sorted by name:
    /// `[permissions]` lowering plus `[android].permissions`.
    pub permissions: Vec<AndroidPermission>,
    /// Permission names explicitly declared under `[android].permissions` (preserved by pruning).
    pub explicit_permissions: BTreeSet<String>,
    /// `<uses-feature>` entries from `[permissions]`, sorted by name.
    pub features: Vec<AndroidFeature>,
    /// `[android.updater]` distribution policy (`play` default vs `direct`).
    pub updater: AndroidUpdaterSection,
}

impl Default for AndroidSection {
    fn default() -> Self {
        Self {
            min_sdk: 24,
            target_sdk: 35,
            version_code: None,
            abis: Vec::new(),
            url_schemes: Vec::new(),
            app_links: Vec::new(),
            sha256_cert_fingerprints: Vec::new(),
            permissions: Vec::new(),
            explicit_permissions: BTreeSet::new(),
            features: Vec::new(),
            updater: AndroidUpdaterSection::default(),
        }
    }
}

/// Maximum `android:versionCode` accepted by Google Play Console.
pub const MAX_ANDROID_VERSION_CODE: u32 = 2_100_000_000;

impl AndroidSection {
    /// Returns the resolved target ABI list, defaulting to `["arm64-v8a"]` when unset.
    #[must_use]
    pub fn resolved_abis(&self) -> Vec<String> {
        if self.abis.is_empty() {
            vec!["arm64-v8a".to_owned()]
        } else {
            self.abis.clone()
        }
    }

    /// Resolves a Play-valid Android `versionCode` (`1..=2_100_000_000`): uses explicit
    /// `[android].version_code` when configured, otherwise bijectively maps `major.minor.patch`
    /// (`minor <= 99`, `patch <= 99`, non-zero) to `major * 10_000 + minor * 100 + patch`.
    /// Unrepresentable versions (e.g. `0.0.0`, `1.2.100`, non-numeric, or overflow) fail closed
    /// with an actionable diagnostic instructing `[android].version_code`.
    pub fn resolved_version_code(&self, info: &ManifestAppInfo) -> Result<u32, ManifestError> {
        if let Some(code) = self.version_code {
            if code == 0 || code > MAX_ANDROID_VERSION_CODE {
                return Err(ManifestError::InvalidField {
                    field: "android.version_code",
                    reason: format!(
                        "version_code {code} is out of Google Play range 1..={MAX_ANDROID_VERSION_CODE}"
                    ),
                });
            }
            return Ok(code);
        }
        let trimmed = info.package_version.trim();
        if trimmed.contains(['-', '+']) {
            return Err(ManifestError::InvalidField {
                field: "android.version_code",
                reason: format!(
                    "package version '{}' carries prerelease/build metadata which collides under default SemVer mapping; set `[android].version_code = <integer>` (1..={MAX_ANDROID_VERSION_CODE}) explicitly",
                    info.package_version
                ),
            });
        }
        let segs: Vec<&str> = trimmed.split('.').collect();
        if segs.len() != 3 {
            return Err(ManifestError::InvalidField {
                field: "android.version_code",
                reason: format!(
                    "cannot derive unique Android versionCode from package version '{}'; set `[android].version_code = <integer>` (1..={MAX_ANDROID_VERSION_CODE}) explicitly",
                    info.package_version
                ),
            });
        }
        let parse_u32 = |seg: &str| {
            seg.trim().parse::<u32>().map_err(|_| ManifestError::InvalidField {
                field: "android.version_code",
                reason: format!(
                    "cannot derive Android versionCode from non-numeric version '{}'; set `[android].version_code = <integer>` explicitly",
                    info.package_version
                ),
            })
        };
        let major = parse_u32(segs[0])?;
        let minor = parse_u32(segs[1])?;
        let patch = parse_u32(segs[2])?;
        if minor >= 100 || patch >= 100 {
            return Err(ManifestError::InvalidField {
                field: "android.version_code",
                reason: format!(
                    "package version '{}' has minor/patch >= 100 which collides under default mapping; set `[android].version_code = <integer>` (1..={MAX_ANDROID_VERSION_CODE}) explicitly",
                    info.package_version
                ),
            });
        }
        let derived = major
            .checked_mul(10_000)
            .and_then(|v| v.checked_add(minor * 100))
            .and_then(|v| v.checked_add(patch))
            .filter(|&v| (1..=MAX_ANDROID_VERSION_CODE).contains(&v))
            .ok_or_else(|| ManifestError::InvalidField {
                field: "android.version_code",
                reason: format!(
                    "package version '{}' produces Android versionCode outside 1..={MAX_ANDROID_VERSION_CODE}; set `[android].version_code = <integer>` explicitly",
                    info.package_version
                ),
            })?;
        Ok(derived)
    }
}

/// One Android `<uses-permission>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidPermission {
    /// Permission name, e.g. `"android.permission.CAMERA"`.
    pub name: String,
    /// Highest API level that needs it (`android:maxSdkVersion`), e.g. `Some(32)` for
    /// `READ_EXTERNAL_STORAGE`, which Android 13 replaced; `None` for every level.
    pub max_sdk: Option<u32>,
}

/// One Android `<uses-feature>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AndroidFeature {
    /// Hardware feature name, e.g. `"android.hardware.camera"`.
    pub name: String,
    /// `true` hides the app on devices without the feature (`android:required`).
    pub required: bool,
}

/// Root validated `nativeview.toml` manifest.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct NvManifest {
    /// Core `[app]` identity, window, and shell configuration.
    pub app: AppSection,
    /// `[storage]` persistence configuration (e.g. Apple iCloud backup exclusion).
    pub storage: StorageSection,
    /// `[build]` wire-pairing, link mode, and size-optimization defaults.
    pub build: BuildSection,
    /// `[assets]` delivery mode (`bundle`, `hybrid`, or `remote`), CDN base URL, and glob filters.
    pub assets: AssetsSection,
    /// `[apple]` deployment targets, URL schemes, usage descriptions, and entitlements.
    pub apple: AppleSection,
    /// `[android]` SDK levels and permissions.
    pub android: AndroidSection,
    /// `[windows]` MSIX package identity and capabilities.
    pub windows: super::WindowsSection,
    /// `[linux]` freedesktop `.desktop` metadata and URL schemes.
    pub linux: super::LinuxSection,
    /// `[web]` static asset and optional browser-extension configuration.
    pub web: WebSection,
    /// Optional `[export]` embeddable component packaging configuration.
    pub export: Option<ExportSection>,
    /// Optional `[docs]` documentation site build configuration.
    pub docs: Option<DocsSection>,
    /// `[signing]` cross-platform code signing configuration.
    pub signing: SigningSection,
    /// `[package]` universal packaging configuration across all target platforms.
    pub package: PackageSection,
    /// `[updater]` self-update, Sparkle/AppInstaller feed, and WASM/asset OTA configuration.
    pub updater: UpdaterSection,
    /// `[deploy]` multi-channel release deployment configuration (`*_env` credentials only).
    pub deploy: DeploySection,
    /// Optional `[ui]` and `[ui.registries]` configuration for `nv add`.
    pub ui: Option<UiSection>,
}

/// Errors returned when parsing, validating, or emitting `nativeview.toml` manifests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// Filesystem read/write failure.
    Io(String),
    /// TOML syntax or unknown-field deserialization failure.
    TomlParse(String),
    /// Semantic validation failure on a specific manifest field.
    InvalidField {
        /// Dotted manifest field name (e.g. `"app.id"`).
        field: &'static str,
        /// Human-readable explanation of why validation failed.
        reason: String,
    },
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "failed to read nativeview.toml: {msg}"),
            Self::TomlParse(msg) => write!(f, "invalid nativeview.toml: {msg}"),
            Self::InvalidField { field, reason } => {
                write!(f, "invalid nativeview.toml field '{field}': {reason}")
            }
        }
    }
}

impl std::error::Error for ManifestError {}
