//! `nativeview.toml` as it is written: sections that refuse unknown keys.

use serde::Deserialize;

use super::super::*;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawNvManifest {
    #[serde(default)]
    pub(super) app: RawAppSection,
    #[serde(default)]
    pub(super) storage: Option<RawStorageSection>,
    #[serde(default)]
    pub(super) build: build::RawBuildSection,
    #[serde(default)]
    pub(super) assets: Option<assets::RawAssetsSection>,
    #[serde(default)]
    pub(super) permissions: BTreeMap<String, permissions::RawPermission>,
    #[serde(default)]
    pub(super) apple: RawAppleSection,
    #[serde(default)]
    pub(super) ios: Option<RawIosSection>,
    #[serde(default)]
    pub(super) android: RawAndroidSection,
    #[serde(default)]
    pub(super) windows: windows::RawWindowsSection,
    #[serde(default)]
    pub(super) linux: linux::RawLinuxSection,
    #[serde(default)]
    pub(super) web: web::RawWebSection,
    #[serde(default)]
    pub(super) export: Option<export::RawExportSection>,
    #[serde(default)]
    pub(super) docs: Option<docs::RawDocsSection>,
    #[serde(default)]
    pub(super) signing: Option<signing::RawSigningSection>,
    #[serde(default)]
    pub(super) package: Option<package::RawPackageSection>,
    #[serde(default)]
    pub(super) updater: Option<updater::RawUpdaterSection>,
    #[serde(default)]
    pub(super) deploy: Option<deploy::RawDeploySection>,
    #[serde(default)]
    pub(super) ui: Option<ui::RawUiSection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawStorageSection {
    pub(super) exclude_from_backup: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawIosSection {
    pub(super) testflight_internal_only: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawAppShellSection {
    pub(super) macos: Option<String>,
    pub(super) linux: Option<String>,
    pub(super) windows: Option<String>,
    pub(super) android: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawAppSection {
    pub(super) name: Option<String>,
    pub(super) id: Option<String>,
    pub(super) executable: Option<String>,
    pub(super) presence: Option<String>,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
    #[serde(default)]
    pub(super) multi_scene: bool,
    #[serde(default)]
    pub(super) pip: bool,
    #[serde(default)]
    pub(super) shell: RawAppShellSection,
    pub(super) icon: Option<String>,
    #[serde(default)]
    pub(super) url_schemes: Vec<String>,
    #[serde(default)]
    pub(super) splash: Option<splash::RawSplashSection>,
    pub(super) keyboard_mode: Option<String>,
    pub(super) frame0_cache: Option<bool>,
    pub(super) privacy_screen: Option<RawPrivacyScreen>,
    pub(super) exclude_from_backup: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(super) enum RawPrivacyScreen {
    Bool(bool),
    Str(String),
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawAppleDmgSection {
    pub(super) volume_name: Option<String>,
    pub(super) background: Option<String>,
    pub(super) auto_install: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawAppleAppClipSection {
    pub(super) name: Option<String>,
    pub(super) id: Option<String>,
    pub(super) executable: Option<String>,
    #[serde(default)]
    pub(super) associated_domains: Vec<String>,
    pub(super) invocation_url: Option<String>,
    pub(super) package: Option<String>,
    #[serde(default)]
    pub(super) no_default_features: bool,
    #[serde(default)]
    pub(super) features: Vec<String>,
    #[serde(default)]
    pub(super) ephemeral_notifications: bool,
    #[serde(default)]
    pub(super) location_confirmation: bool,
    #[serde(default)]
    pub(super) url_schemes: Vec<String>,
    #[serde(default)]
    pub(super) entitlements: BTreeMap<String, EntitlementValue>,
    pub(super) profile: Option<String>,
    pub(super) modules: Option<Vec<String>>,
    #[serde(default)]
    pub(super) assets: Option<assets::RawAssetsSection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawAppleSection {
    pub(super) min_macos: Option<String>,
    pub(super) min_ios: Option<String>,
    pub(super) team_id: Option<String>,
    pub(super) app_store_id: Option<String>,
    #[serde(default)]
    pub(super) url_schemes: Vec<String>,
    #[serde(default)]
    pub(super) associated_domains: Vec<String>,
    #[serde(default)]
    pub(super) usage_descriptions: BTreeMap<String, String>,
    #[serde(default)]
    pub(super) entitlements: BTreeMap<String, EntitlementValue>,
    pub(super) uses_non_exempt_encryption: Option<bool>,
    pub(super) export_compliance_code: Option<String>,
    pub(super) testflight_internal_only: Option<bool>,
    pub(super) dmg: Option<RawAppleDmgSection>,
    #[serde(default)]
    pub(super) app_clip: Option<RawAppleAppClipSection>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawAndroidAppLink {
    pub(super) scheme: Option<String>,
    pub(super) host: String,
    pub(super) path_prefix: Option<String>,
    pub(super) auto_verify: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawAndroidSection {
    pub(super) min_sdk: Option<u32>,
    pub(super) target_sdk: Option<u32>,
    pub(super) version_code: Option<u32>,
    #[serde(default)]
    pub(super) abis: Vec<String>,
    #[serde(default)]
    pub(super) url_schemes: Vec<String>,
    #[serde(default)]
    pub(super) app_links: Vec<RawAndroidAppLink>,
    #[serde(default)]
    pub(super) sha256_cert_fingerprints: Vec<String>,
    #[serde(default)]
    pub(super) permissions: Vec<String>,
    #[serde(default)]
    pub(super) updater: updater::RawAndroidUpdaterSection,
}
