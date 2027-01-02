//! The `[android]` section of `nativeview.toml`.

use std::collections::BTreeSet;

use super::{ManifestAppInfo, ManifestError};
use crate::manifest::AndroidUpdaterSection;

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
