//! Link-time native capability & sub-permission reachability pruning and Apple `ITMS-90683`
//! purpose-string verification for `nv build`.
//!
//! Derives all OS permission, entitlement, and feature keys directly from the single-source
//! [`nativeview_cli::manifest::CAPABILITIES`] registry (zero duplicated key tables), preserves
//! app-explicit platform escape hatches (`[apple.usage_descriptions]`, `[apple.entitlements]`,
//! `[android].permissions`), honors [`PermissionPlatforms`] scoping, and verifies every linked
//! sensitive Apple capability ships a non-empty purpose string (`ITMS-90683`).

use std::collections::BTreeSet;

use nativeview_cli::manifest::{
    Capability, ModulePermission, NvManifest, PermissionPlatforms, CAPABILITIES,
};

/// Links a capability key in [`CAPABILITIES`] to the NV host modules that invoke its OS APIs.
#[derive(Debug, Clone, Copy)]
struct ModuleCapabilityBinding {
    capability: &'static str,
    modules: &'static [&'static str],
    reached_by_wire: bool,
}

/// NV module-backed capabilities eligible for link-time pruning when unlinked.
/// Capabilities not listed here (e.g. `location`, `bluetooth`, `calendars`, `contacts`, `motion`)
/// are always preserved when declared by the app manifest.
const MODULE_CAPABILITY_BINDINGS: &[ModuleCapabilityBinding] = &[
    ModuleCapabilityBinding {
        capability: "camera",
        modules: &["camera", "media-picker"],
        reached_by_wire: false,
    },
    ModuleCapabilityBinding {
        capability: "microphone",
        modules: &["camera", "media-picker", "audio", "video"],
        reached_by_wire: false,
    },
    ModuleCapabilityBinding {
        capability: "photos",
        modules: &["media-picker", "camera", "image", "share"],
        reached_by_wire: false,
    },
    ModuleCapabilityBinding {
        capability: "photos_add",
        modules: &["media-picker", "camera", "image", "share"],
        reached_by_wire: false,
    },
    ModuleCapabilityBinding {
        capability: "face_id",
        modules: &["biometrics"],
        reached_by_wire: false,
    },
    ModuleCapabilityBinding {
        capability: "notifications",
        modules: &["notifications"],
        reached_by_wire: false,
    },
    ModuleCapabilityBinding {
        capability: "haptics",
        modules: &["haptics"],
        reached_by_wire: false,
    },
    ModuleCapabilityBinding {
        capability: "local_network",
        modules: &["network", "local-network"],
        reached_by_wire: true,
    },
    ModuleCapabilityBinding {
        capability: "network",
        modules: &[
            "network",
            "http",
            "websocket",
            "updater",
            "web-auth",
            "webview",
            "ai",
            "sync",
            "image",
            "video",
        ],
        reached_by_wire: true,
    },
    ModuleCapabilityBinding {
        capability: "files",
        modules: &["filesystem", "storage", "document-extract", "share"],
        reached_by_wire: false,
    },
];

/// Summary of entries pruned during link-time capability reachability analysis.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct PermissionPruneReport {
    pub pruned_apple_usage_keys: Vec<String>,
    pub pruned_apple_entitlements: Vec<String>,
    pub pruned_android_permissions: Vec<String>,
    pub pruned_android_features: Vec<String>,
}

impl PermissionPruneReport {
    pub(crate) fn is_empty(&self) -> bool {
        self.pruned_apple_usage_keys.is_empty()
            && self.pruned_apple_entitlements.is_empty()
            && self.pruned_android_permissions.is_empty()
            && self.pruned_android_features.is_empty()
    }

    pub(crate) fn summary_line(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let mut parts = Vec::new();
        if !self.pruned_apple_usage_keys.is_empty() {
            parts.push(format!("Info.plist: {}", self.pruned_apple_usage_keys.join(", ")));
        }
        if !self.pruned_apple_entitlements.is_empty() {
            parts.push(format!("entitlements: {}", self.pruned_apple_entitlements.join(", ")));
        }
        if !self.pruned_android_permissions.is_empty() {
            parts.push(format!("Android perms: {}", self.pruned_android_permissions.join(", ")));
        }
        if !self.pruned_android_features.is_empty() {
            parts.push(format!("Android features: {}", self.pruned_android_features.join(", ")));
        }
        Some(format!("pruned unreachable permissions ({})", parts.join("; ")))
    }
}

fn normalize_module_token(raw: &str) -> String {
    raw.trim()
        .chars()
        .map(|c| if c == '_' { '-' } else { c.to_ascii_lowercase() })
        .collect()
}

fn normalized_module_set(linked_modules: &[String]) -> BTreeSet<String> {
    linked_modules.iter().map(|m| normalize_module_token(m)).collect()
}

/// Filters `module_permissions` to entries whose module-owned capability is reachable by
/// `linked_modules` (keeping non-module-owned capabilities intact).
pub(crate) fn filter_module_permissions_for_modules(
    module_permissions: &[ModulePermission],
    linked_modules: &[String],
) -> Vec<ModulePermission> {
    let linked_set = normalized_module_set(linked_modules);
    module_permissions
        .iter()
        .filter(|mp| {
            MODULE_CAPABILITY_BINDINGS
                .iter()
                .find(|b| b.capability == mp.key)
                .is_none_or(|b| b.modules.iter().any(|m| linked_set.contains(*m)))
        })
        .cloned()
        .collect()
}

fn lookup_capability(key: &str) -> Option<&'static Capability> {
    CAPABILITIES.iter().find(|c| c.key == key)
}

fn capability_is_reachable_on(
    binding: &ModuleCapabilityBinding,
    platform: PermissionPlatforms,
    linked_set: &BTreeSet<String>,
    wire_enabled: bool,
    module_permissions: &[ModulePermission],
) -> bool {
    if binding.reached_by_wire && wire_enabled {
        return true;
    }
    // Check explicit module-permission platform declarations FIRST so platform-scoped modules
    // (e.g. `media-picker` declaring `camera = ["apple"]`) never leak onto excluded platforms.
    let declared_entries: Vec<&ModulePermission> = module_permissions
        .iter()
        .filter(|mp| mp.key == binding.capability)
        .collect();
    if !declared_entries.is_empty() {
        return declared_entries.iter().any(|mp| mp.platforms.contains(platform));
    }
    binding.modules.iter().any(|m| linked_set.contains(*m))
}

/// Returns a cloned [`NvManifest`] with unreachable module-owned OS permissions pruned for the
/// given linked host module set, `wire_enabled` flag, and linked `module_permissions`.
///
/// Explicit platform escape hatches (`[apple.usage_descriptions]`, `[apple.entitlements]`,
/// `[android].permissions`) are never pruned so app-owned native code keeps its declarations.
/// Dead Android `<uses-permission>` entries whose `maxSdkVersion < min_sdk` are always pruned.
pub(crate) fn prune_unreachable_permissions(
    manifest: &NvManifest,
    linked_modules: &[String],
    module_permissions: &[ModulePermission],
    wire_enabled: bool,
) -> (NvManifest, PermissionPruneReport) {
    let linked_set = normalized_module_set(linked_modules);
    let mut reachable_apple_usage: BTreeSet<&'static str> = BTreeSet::new();
    let mut owned_apple_usage: BTreeSet<&'static str> = BTreeSet::new();
    let mut reachable_apple_ent: BTreeSet<&'static str> = BTreeSet::new();
    let mut owned_apple_ent: BTreeSet<&'static str> = BTreeSet::new();
    let mut reachable_android_perm: BTreeSet<&'static str> = BTreeSet::new();
    let mut owned_android_perm: BTreeSet<&'static str> = BTreeSet::new();
    let mut reachable_android_feat: BTreeSet<&'static str> = BTreeSet::new();
    let mut owned_android_feat: BTreeSet<&'static str> = BTreeSet::new();

    for binding in MODULE_CAPABILITY_BINDINGS {
        let Some(cap) = lookup_capability(binding.capability) else {
            continue;
        };
        let reached_apple = capability_is_reachable_on(
            binding,
            PermissionPlatforms::APPLE,
            &linked_set,
            wire_enabled,
            module_permissions,
        );
        let reached_android = capability_is_reachable_on(
            binding,
            PermissionPlatforms::ANDROID,
            &linked_set,
            wire_enabled,
            module_permissions,
        );
        for &k in cap.apple_usage {
            owned_apple_usage.insert(k);
            if reached_apple {
                reachable_apple_usage.insert(k);
            }
        }
        for &k in cap.apple_entitlements {
            owned_apple_ent.insert(k);
            if reached_apple {
                reachable_apple_ent.insert(k);
            }
        }
        for &(perm_name, _) in cap.android {
            // INTERNET is unconditionally emitted by `emit_android_manifest_xml`; do not prune it here.
            if perm_name == "android.permission.INTERNET" {
                continue;
            }
            owned_android_perm.insert(perm_name);
            if reached_android {
                reachable_android_perm.insert(perm_name);
            }
        }
        for &feat in cap.android_features {
            owned_android_feat.insert(feat);
            if reached_android {
                reachable_android_feat.insert(feat);
            }
        }
    }

    let mut pruned = manifest.clone();
    let mut report = PermissionPruneReport::default();

    pruned.apple.usage_descriptions.retain(|key, _| {
        let app_explicit = manifest.apple.explicit_usage_descriptions.contains(key);
        if !app_explicit
            && owned_apple_usage.contains(key.as_str())
            && !reachable_apple_usage.contains(key.as_str())
        {
            report.pruned_apple_usage_keys.push(key.clone());
            false
        } else {
            true
        }
    });

    pruned.apple.entitlements.retain(|key, _| {
        let app_explicit = manifest.apple.explicit_entitlements.contains(key);
        if !app_explicit
            && owned_apple_ent.contains(key.as_str())
            && !reachable_apple_ent.contains(key.as_str())
        {
            report.pruned_apple_entitlements.push(key.clone());
            false
        } else {
            true
        }
    });

    let min_sdk = pruned.android.min_sdk;
    pruned.android.permissions.retain(|perm| {
        let dead_max_sdk = perm.max_sdk.is_some_and(|max| max < min_sdk);
        let app_explicit = manifest.android.explicit_permissions.contains(&perm.name);
        let unlinked_owned = !app_explicit
            && owned_android_perm.contains(perm.name.as_str())
            && !reachable_android_perm.contains(perm.name.as_str());
        if dead_max_sdk || unlinked_owned {
            report.pruned_android_permissions.push(perm.name.clone());
            false
        } else {
            true
        }
    });

    pruned.android.features.retain(|feat| {
        if owned_android_feat.contains(feat.name.as_str())
            && !reachable_android_feat.contains(feat.name.as_str())
        {
            report.pruned_android_features.push(feat.name.clone());
            false
        } else {
            true
        }
    });

    (pruned, report)
}

/// Required Apple `Info.plist` purpose string for a linked native capability (guards `ITMS-90683`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MissingApplePurposeString {
    pub capability: &'static str,
    pub plist_key: &'static str,
    pub source_module: String,
}

/// Verifies that every linked Apple-sensitive capability has a non-empty `Info.plist` usage
/// description, preventing App Store Connect `ITMS-90683` rejections.
pub(crate) fn verify_apple_purpose_strings(
    manifest: &NvManifest,
    linked_modules: &[String],
    module_permissions: &[ModulePermission],
) -> Result<(), String> {
    let linked_set = normalized_module_set(linked_modules);
    let mut missing: Vec<MissingApplePurposeString> = Vec::new();

    for mp in module_permissions {
        if !mp.platforms.contains(PermissionPlatforms::APPLE) {
            continue;
        }
        let Some(cap) = lookup_capability(&mp.key) else {
            continue;
        };
        for &plist_key in cap.apple_usage {
            let valid = manifest
                .apple
                .usage_descriptions
                .get(plist_key)
                .is_some_and(|v| !v.trim().is_empty());
            if !valid && !missing.iter().any(|m| m.plist_key == plist_key) {
                missing.push(MissingApplePurposeString {
                    capability: cap.key,
                    plist_key,
                    source_module: format!("module permission `{}`", mp.key),
                });
            }
        }
    }

    const STRICT_APPLE_MODULE_KEYS: &[(&str, &str, &str)] = &[
        ("camera", "camera", "NSCameraUsageDescription"),
        ("biometrics", "face_id", "NSFaceIDUsageDescription"),
    ];
    for &(module_tok, cap_key, plist_key) in STRICT_APPLE_MODULE_KEYS {
        if !linked_set.contains(module_tok) {
            continue;
        }
        let valid = manifest
            .apple
            .usage_descriptions
            .get(plist_key)
            .is_some_and(|v| !v.trim().is_empty());
        if !valid && !missing.iter().any(|m| m.plist_key == plist_key) {
            missing.push(MissingApplePurposeString {
                capability: cap_key,
                plist_key,
                source_module: format!("linked host module `{module_tok}`"),
            });
        }
    }

    if missing.is_empty() {
        return Ok(());
    }

    let mut msg = String::from(
        "Apple App Store ITMS-90683 check failed: missing required Info.plist purpose string(s) for linked native capabilities:\n",
    );
    for item in &missing {
        msg.push_str(&format!(
            "  - {} (required by {}): add `{} = \"<user-facing reason>\"` under `[permissions]` in nativeview.toml\n",
            item.plist_key, item.source_module, item.capability
        ));
    }
    Err(msg)
}
