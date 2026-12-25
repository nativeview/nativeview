//! Unified `[permissions]` table: one capability registry ([`CAPABILITIES`]) lowered into Apple
//! `Info.plist` usage descriptions and entitlements, Android `<uses-permission>` /
//! `<uses-feature>`, and Windows `AppxManifest.xml` capabilities.
//!
//! ```toml
//! [permissions]
//! camera = "Scan receipts with the camera"        # reason shown in the OS prompt
//! microphone = { reason = "Record voice notes", required = true }
//! notifications = true                            # no reason needed
//! ```
//!
//! The platform sections (`[apple.usage_descriptions]`, `[apple.entitlements]`,
//! `[android].permissions`, `[windows.capabilities]`) stay as escape hatches: they are applied
//! after this lowering and win on conflicts.
//!
//! Modules declare the keys every app linking them needs in
//! `[package.metadata.nativeview.permissions]` ([`ModulePermission`]): `camera = true` for every
//! platform or `camera = ["apple"]` for some. They lower like `key = true` on those platforms
//! unless the app's `[permissions]` sets the key itself.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::types::{AndroidFeature, EntitlementValue, ManifestError};
use super::validate_non_empty_label;
use super::windows::WindowsCapability;

/// One cross-platform capability and what it lowers to on each platform.
pub(crate) struct Capability {
    /// Key in `[permissions]`.
    pub key: &'static str,
    /// Reason used for `key = true` where the OS shows one in its permission prompt.
    pub default_reason: &'static str,
    /// Apple `Info.plist` keys that receive the reason.
    pub apple_usage: &'static [&'static str],
    /// macOS App Sandbox / hardened-runtime entitlements set to `true`.
    pub apple_entitlements: &'static [&'static str],
    /// Android `<uses-permission>` names with an optional `android:maxSdkVersion`.
    pub android: &'static [(&'static str, Option<u32>)],
    /// Android `<uses-feature>` names (`required` comes from the entry, default `false`).
    pub android_features: &'static [&'static str],
    /// Windows capabilities in `[windows.capabilities]` syntax.
    pub windows: &'static [&'static str],
}

const fn cap(key: &'static str, default_reason: &'static str) -> Capability {
    Capability {
        key,
        default_reason,
        apple_usage: &[],
        apple_entitlements: &[],
        android: &[],
        android_features: &[],
        windows: &[],
    }
}

/// Every capability `[permissions]` accepts, in lowering order. When two entries set the same
/// Apple usage key, the earlier entry's reason wins (`location` before `location_always`).
pub(crate) const CAPABILITIES: &[Capability] = &[
    Capability {
        apple_usage: &["NSCameraUsageDescription"],
        apple_entitlements: &["com.apple.security.device.camera"],
        android: &[("android.permission.CAMERA", None)],
        android_features: &["android.hardware.camera"],
        windows: &["webcam"],
        ..cap("camera", "Used to take photos and record video.")
    },
    Capability {
        apple_usage: &["NSMicrophoneUsageDescription"],
        apple_entitlements: &["com.apple.security.device.audio-input"],
        android: &[("android.permission.RECORD_AUDIO", None)],
        android_features: &["android.hardware.microphone"],
        windows: &["microphone"],
        ..cap("microphone", "Used to record audio.")
    },
    Capability {
        apple_usage: &["NSPhotoLibraryUsageDescription"],
        apple_entitlements: &["com.apple.security.personal-information.photos-library"],
        android: &[
            ("android.permission.READ_MEDIA_IMAGES", None),
            ("android.permission.READ_MEDIA_VIDEO", None),
            ("android.permission.READ_EXTERNAL_STORAGE", Some(32)),
        ],
        windows: &["picturesLibrary", "videosLibrary"],
        ..cap("photos", "Used to choose photos and videos from your library.")
    },
    Capability {
        apple_usage: &["NSPhotoLibraryAddUsageDescription"],
        apple_entitlements: &["com.apple.security.personal-information.photos-library"],
        android: &[("android.permission.WRITE_EXTERNAL_STORAGE", Some(28))],
        windows: &["picturesLibrary", "videosLibrary"],
        ..cap("photos_add", "Used to save photos and videos to your library.")
    },
    Capability {
        android: &[("android.permission.POST_NOTIFICATIONS", None)],
        ..cap("notifications", "")
    },
    Capability {
        apple_usage: &["NSLocationWhenInUseUsageDescription"],
        apple_entitlements: &["com.apple.security.personal-information.location"],
        android: &[
            ("android.permission.ACCESS_COARSE_LOCATION", None),
            ("android.permission.ACCESS_FINE_LOCATION", None),
        ],
        android_features: &["android.hardware.location.gps"],
        windows: &["location"],
        ..cap("location", "Used to show content near you.")
    },
    Capability {
        apple_usage: &[
            "NSLocationAlwaysAndWhenInUseUsageDescription",
            "NSLocationWhenInUseUsageDescription",
        ],
        apple_entitlements: &["com.apple.security.personal-information.location"],
        android: &[
            ("android.permission.ACCESS_BACKGROUND_LOCATION", None),
            ("android.permission.ACCESS_COARSE_LOCATION", None),
            ("android.permission.ACCESS_FINE_LOCATION", None),
        ],
        android_features: &["android.hardware.location.gps"],
        windows: &["location"],
        ..cap("location_always", "Used to follow your location while the app is in the background.")
    },
    Capability {
        apple_usage: &["NSBluetoothAlwaysUsageDescription"],
        apple_entitlements: &["com.apple.security.device.bluetooth"],
        android: &[
            ("android.permission.BLUETOOTH_CONNECT", None),
            ("android.permission.BLUETOOTH_SCAN", None),
            ("android.permission.BLUETOOTH", Some(30)),
            ("android.permission.BLUETOOTH_ADMIN", Some(30)),
        ],
        android_features: &["android.hardware.bluetooth_le"],
        windows: &["bluetooth"],
        ..cap("bluetooth", "Used to connect to nearby Bluetooth devices.")
    },
    Capability {
        apple_entitlements: &["com.apple.security.network.client"],
        android: &[
            ("android.permission.INTERNET", None),
            ("android.permission.ACCESS_NETWORK_STATE", None),
        ],
        windows: &["internetClient"],
        ..cap("network", "")
    },
    Capability {
        apple_usage: &["NSLocalNetworkUsageDescription"],
        apple_entitlements: &[
            "com.apple.security.network.client",
            "com.apple.security.network.server",
        ],
        android: &[
            ("android.permission.ACCESS_WIFI_STATE", None),
            ("android.permission.CHANGE_WIFI_MULTICAST_STATE", None),
        ],
        windows: &["privateNetworkClientServer"],
        ..cap("local_network", "Used to find and connect to devices on your local network.")
    },
    Capability {
        apple_usage: &["NSFaceIDUsageDescription"],
        android: &[("android.permission.USE_BIOMETRIC", None)],
        ..cap("face_id", "Used to confirm it is you before unlocking protected data.")
    },
    Capability {
        apple_usage: &["NSCalendarsFullAccessUsageDescription", "NSCalendarsUsageDescription"],
        apple_entitlements: &["com.apple.security.personal-information.calendars"],
        android: &[
            ("android.permission.READ_CALENDAR", None),
            ("android.permission.WRITE_CALENDAR", None),
        ],
        windows: &["appointments"],
        ..cap("calendars", "Used to read and add calendar events.")
    },
    Capability {
        apple_usage: &["NSContactsUsageDescription"],
        apple_entitlements: &["com.apple.security.personal-information.addressbook"],
        android: &[("android.permission.READ_CONTACTS", None)],
        windows: &["contacts"],
        ..cap("contacts", "Used to find people in your contacts.")
    },
    Capability {
        apple_usage: &["NSMotionUsageDescription"],
        android: &[("android.permission.ACTIVITY_RECOGNITION", None)],
        windows: &["activity"],
        ..cap("motion", "Used to count steps and detect your activity.")
    },
    Capability {
        android: &[("android.permission.VIBRATE", None)],
        ..cap("haptics", "")
    },
    Capability {
        apple_entitlements: &["com.apple.security.files.user-selected.read-write"],
        ..cap("files", "")
    },
];

/// One `[permissions]` value: `true`/`false`, a reason string, or a table.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(crate) enum RawPermission {
    /// `camera = true` (default reason) or `camera = false` (not requested).
    Enabled(bool),
    /// `camera = "Scan receipts"`.
    Reason(String),
    /// `camera = { reason = "Scan receipts", required = true }`.
    Detailed(RawPermissionTable),
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawPermissionTable {
    reason: Option<String>,
    #[serde(default)]
    required: bool,
}

/// Platform entries produced from `[permissions]`, before the escape hatches are applied.
#[derive(Debug, Default)]
pub(crate) struct LoweredPermissions {
    pub usage_descriptions: BTreeMap<String, String>,
    pub entitlements: BTreeMap<String, EntitlementValue>,
    pub android_permissions: BTreeMap<String, Option<u32>>,
    pub android_features: BTreeMap<String, bool>,
    pub windows_capabilities: BTreeSet<WindowsCapability>,
}

impl LoweredPermissions {
    /// Android hardware features sorted by name.
    pub fn android_feature_list(&self) -> Vec<AndroidFeature> {
        self.android_features
            .iter()
            .map(|(name, required)| AndroidFeature { name: name.clone(), required: *required })
            .collect()
    }
}

fn known_keys() -> String {
    CAPABILITIES.iter().map(|c| c.key).collect::<Vec<_>>().join(", ")
}

/// Set of the platform families a capability lowers into (the columns of [`Capability`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PermissionPlatforms(u8);

impl PermissionPlatforms {
    /// Info.plist usage descriptions and macOS entitlements (iOS, macOS, tvOS).
    pub const APPLE: Self = Self(1);
    /// `AndroidManifest.xml` permissions and features.
    pub const ANDROID: Self = Self(2);
    /// `AppxManifest.xml` capabilities.
    pub const WINDOWS: Self = Self(4);
    /// Every platform family.
    pub const ALL: Self = Self(7);
    const NAMES: [(&'static str, Self); 3] =
        [("apple", Self::APPLE), ("android", Self::ANDROID), ("windows", Self::WINDOWS)];

    /// Parses platform family names (`apple`, `android`, `windows`); the list must be non-empty.
    pub fn parse<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<Self, String> {
        let mut set = Self(0);
        for name in names {
            let (_, p) = Self::NAMES.iter().find(|(n, _)| *n == name).ok_or_else(|| {
                format!("unknown platform '{name}' (known: apple, android, windows)")
            })?;
            set = set.union(*p);
        }
        if set.0 == 0 {
            return Err("list at least one platform (apple, android, windows) or use `true`".to_owned());
        }
        Ok(set)
    }

    /// Platforms in either set.
    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether every platform of `other` is in this set.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// One `[package.metadata.nativeview.permissions]` entry of a module the app links.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModulePermission {
    /// `[permissions]` key, e.g. `"camera"`.
    pub key: String,
    /// Platforms the module needs it on.
    pub platforms: PermissionPlatforms,
}

/// Validates `[permissions]` and lowers every enabled capability into platform entries.
/// `module_permissions` (from linked modules' Cargo metadata) count as `key = true` on their
/// platforms unless `raw` sets the key, which then applies everywhere.
pub(crate) fn lower_permissions(
    mut raw: BTreeMap<String, RawPermission>,
    module_permissions: &[ModulePermission],
) -> Result<LoweredPermissions, ManifestError> {
    if let Some(unknown) =
        module_permissions.iter().find(|m| !CAPABILITIES.iter().any(|c| c.key == m.key))
    {
        return Err(ManifestError::InvalidField {
            field: "package.metadata.nativeview.permissions",
            reason: format!(
                "a linked module declares unknown permission '{}' (known: {})",
                unknown.key,
                known_keys()
            ),
        });
    }
    if let Some(unknown) = raw.keys().find(|k| !CAPABILITIES.iter().any(|c| c.key == k.as_str())) {
        return Err(ManifestError::InvalidField {
            field: "permissions",
            reason: format!(
                "unknown permission '{unknown}' (known: {}); use the platform sections for anything else",
                known_keys()
            ),
        });
    }
    let mut out = LoweredPermissions::default();
    for capability in CAPABILITIES {
        let Some(value) = raw.remove(capability.key) else {
            let modules = module_permissions
                .iter()
                .filter(|m| m.key == capability.key)
                .map(|m| m.platforms)
                .reduce(PermissionPlatforms::union);
            if let Some(platforms) = modules {
                out.add(capability, capability.default_reason, false, platforms)?;
            }
            continue;
        };
        let (reason, required) = match value {
            RawPermission::Enabled(false) => continue,
            RawPermission::Enabled(true) => (capability.default_reason.to_owned(), false),
            RawPermission::Reason(r) => (validate_non_empty_label("permissions", &r)?, false),
            RawPermission::Detailed(t) => {
                let reason = match t.reason {
                    Some(r) => validate_non_empty_label("permissions", &r)?,
                    None => capability.default_reason.to_owned(),
                };
                if t.required && capability.android_features.is_empty() {
                    return Err(ManifestError::InvalidField {
                        field: "permissions",
                        reason: format!(
                            "'{}.required' has no effect: it marks a hardware feature the app cannot run without, and '{}' needs none",
                            capability.key, capability.key
                        ),
                    });
                }
                (reason, t.required)
            }
        };
        out.add(capability, &reason, required, PermissionPlatforms::ALL)?;
    }
    Ok(out)
}

impl LoweredPermissions {
    /// Adds `capability`'s entries for `platforms`.
    fn add(
        &mut self,
        capability: &Capability,
        reason: &str,
        required: bool,
        platforms: PermissionPlatforms,
    ) -> Result<(), ManifestError> {
        if platforms.contains(PermissionPlatforms::APPLE) {
            for key in capability.apple_usage {
                self.usage_descriptions.entry((*key).to_owned()).or_insert_with(|| reason.to_owned());
            }
            for key in capability.apple_entitlements {
                self.entitlements.insert((*key).to_owned(), EntitlementValue::Bool(true));
            }
        }
        if platforms.contains(PermissionPlatforms::ANDROID) {
            for (name, max_sdk) in capability.android {
                // Two capabilities requesting one permission keep the wider API range.
                let slot = self.android_permissions.entry((*name).to_owned()).or_insert(*max_sdk);
                *slot = match (*slot, *max_sdk) {
                    (Some(a), Some(b)) => Some(a.max(b)),
                    _ => None,
                };
            }
            for name in capability.android_features {
                *self.android_features.entry((*name).to_owned()).or_insert(false) |= required;
            }
        }
        if platforms.contains(PermissionPlatforms::WINDOWS) {
            for name in capability.windows {
                self.windows_capabilities.insert(WindowsCapability::parse(name)?);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
