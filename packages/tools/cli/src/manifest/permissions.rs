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
//! `[package.metadata.nativeview] permissions = ["camera"]`; those lower like `key = true` unless
//! the app's `[permissions]` sets the key itself.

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

/// Validates `[permissions]` and lowers every enabled capability into platform entries.
/// `module_permissions` (from linked modules' Cargo metadata) count as `key = true` unless
/// `raw` sets the key.
pub(crate) fn lower_permissions(
    mut raw: BTreeMap<String, RawPermission>,
    module_permissions: &[String],
) -> Result<LoweredPermissions, ManifestError> {
    if let Some(unknown) =
        module_permissions.iter().find(|k| !CAPABILITIES.iter().any(|c| c.key == k.as_str()))
    {
        return Err(ManifestError::InvalidField {
            field: "package.metadata.nativeview.permissions",
            reason: format!("a linked module declares unknown permission '{unknown}' (known: {})", known_keys()),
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
    for key in module_permissions {
        raw.entry(key.clone()).or_insert(RawPermission::Enabled(true));
    }
    for capability in CAPABILITIES {
        let Some(value) = raw.remove(capability.key) else { continue };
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
        for key in capability.apple_usage {
            out.usage_descriptions.entry((*key).to_owned()).or_insert_with(|| reason.clone());
        }
        for key in capability.apple_entitlements {
            out.entitlements.insert((*key).to_owned(), EntitlementValue::Bool(true));
        }
        for (name, max_sdk) in capability.android {
            // Two capabilities requesting one permission keep the wider API range.
            let slot = out.android_permissions.entry((*name).to_owned()).or_insert(*max_sdk);
            *slot = match (*slot, *max_sdk) {
                (Some(a), Some(b)) => Some(a.max(b)),
                _ => None,
            };
        }
        for name in capability.android_features {
            *out.android_features.entry((*name).to_owned()).or_insert(false) |= required;
        }
        for name in capability.windows {
            out.windows_capabilities.insert(WindowsCapability::parse(name)?);
        }
    }
    Ok(out)
}
