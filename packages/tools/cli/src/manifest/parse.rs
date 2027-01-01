//! `nativeview.toml` deserialization (`#[serde(deny_unknown_fields)]` raw sections) and
//! validation into [`NvManifest`].

use serde::Deserialize;

use super::*;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNvManifest {
    #[serde(default)]
    app: RawAppSection,
    #[serde(default)]
    storage: Option<RawStorageSection>,
    #[serde(default)]
    build: build::RawBuildSection,
    #[serde(default)]
    assets: Option<assets::RawAssetsSection>,
    #[serde(default)]
    permissions: BTreeMap<String, permissions::RawPermission>,
    #[serde(default)]
    apple: RawAppleSection,
    #[serde(default)]
    ios: Option<RawIosSection>,
    #[serde(default)]
    android: RawAndroidSection,
    #[serde(default)]
    windows: windows::RawWindowsSection,
    #[serde(default)]
    linux: linux::RawLinuxSection,
    #[serde(default)]
    web: web::RawWebSection,
    #[serde(default)]
    export: Option<export::RawExportSection>,
    #[serde(default)]
    docs: Option<docs::RawDocsSection>,
    #[serde(default)]
    signing: Option<signing::RawSigningSection>,
    #[serde(default)]
    package: Option<package::RawPackageSection>,
    #[serde(default)]
    updater: Option<updater::RawUpdaterSection>,
    #[serde(default)]
    deploy: Option<deploy::RawDeploySection>,
    #[serde(default)]
    ui: Option<ui::RawUiSection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStorageSection {
    exclude_from_backup: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIosSection {
    testflight_internal_only: Option<bool>,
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
    keyboard_mode: Option<String>,
    frame0_cache: Option<bool>,
    privacy_screen: Option<RawPrivacyScreen>,
    exclude_from_backup: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawPrivacyScreen {
    Bool(bool),
    Str(String),
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAppleDmgSection {
    volume_name: Option<String>,
    background: Option<String>,
    auto_install: Option<bool>,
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
    uses_non_exempt_encryption: Option<bool>,
    export_compliance_code: Option<String>,
    testflight_internal_only: Option<bool>,
    dmg: Option<RawAppleDmgSection>,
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
    version_code: Option<u32>,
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
    #[serde(default)]
    updater: updater::RawAndroidUpdaterSection,
}

fn validate_entitlement_value(
    field: &'static str,
    v: EntitlementValue,
) -> Result<EntitlementValue, ManifestError> {
    match v {
        EntitlementValue::Bool(b) => Ok(EntitlementValue::Bool(b)),
        EntitlementValue::String(s) => Ok(EntitlementValue::String(validate_non_empty_label(field, &s)?)),
        EntitlementValue::Array(items) => items
            .into_iter()
            .map(|item| validate_non_empty_label(field, &item))
            .collect::<Result<Vec<_>, _>>()
            .map(EntitlementValue::Array),
    }
}

impl NvManifest {
    /// Parses and validates an `nativeview.toml` document string.
    pub fn parse_toml(src: &str) -> Result<Self, ManifestError> {
        Self::parse_toml_with_module_permissions(src, &[])
    }

    /// [`Self::parse_toml`] plus `module_permissions` (from linked modules'
    /// `[package.metadata.nativeview.permissions]`), enabled with default reasons on their
    /// platforms unless `[permissions]` sets the key (a reason overrides, `false` opts out).
    pub fn parse_toml_with_module_permissions(
        src: &str,
        module_permissions: &[ModulePermission],
    ) -> Result<Self, ManifestError> {
        let raw: RawNvManifest =
            toml::from_str(src).map_err(|e| ManifestError::TomlParse(e.to_string()))?;

        let presence = match raw.app.presence.as_deref() {
            Some(s) => AppPresenceConfig::parse(s)?,
            None => AppPresenceConfig::Standard,
        };
        let keyboard_mode = match raw.app.keyboard_mode.as_deref() {
            Some(s) => nativeview_abi::KeyboardMode::from_name(s).ok_or_else(|| {
                ManifestError::InvalidField {
                    field: "app.keyboard_mode",
                    reason: format!(
                        "invalid value '{s}' (expected \"auto\", \"overlay\", or \"resize\")"
                    ),
                }
            })?,
            None => nativeview_abi::KeyboardMode::Auto,
        };
        let name = raw.app.name.as_deref().map(|v| validate_non_empty_label("app.name", v)).transpose()?;
        let id = raw.app.id.as_deref().map(|v| validate_app_id("app.id", v)).transpose()?;
        let executable = raw
            .app
            .executable
            .as_deref()
            .map(|v| validate_single_filename("app.executable", v))
            .transpose()?;
        if let Some(0) = raw.app.width { return Err(ManifestError::InvalidField { field: "app.width", reason: "must be >= 1".to_owned() }); }
        if let Some(0) = raw.app.height { return Err(ManifestError::InvalidField { field: "app.height", reason: "must be >= 1".to_owned() }); }
        let shell = AppShellSection {
            macos: validate_shell_choice("app.shell.macos", raw.app.shell.macos, &["macos", "skia", "tui"])?,
            linux: validate_shell_choice("app.shell.linux", raw.app.shell.linux, &["gtk", "qt", "skia", "tui"])?,
            windows: validate_shell_choice("app.shell.windows", raw.app.shell.windows, &["windows", "skia", "tui"])?,
            android: raw.app.shell.android.as_deref().map(AndroidShell::parse).transpose()?,
        };
        let icon = raw.app.icon.as_deref().map(|v| validate_artwork_path("app.icon", v)).transpose()?;
        let mut app_url_schemes = Vec::with_capacity(raw.app.url_schemes.len());
        for s in raw.app.url_schemes { app_url_schemes.push(validate_url_scheme("app.url_schemes", &s)?); }
        let splash = splash::parse_splash_section(raw.app.splash)?;
        let mut explicit_apple_schemes = Vec::with_capacity(raw.apple.url_schemes.len());
        for s in raw.apple.url_schemes { explicit_apple_schemes.push(validate_url_scheme("apple.url_schemes", &s)?); }
        let url_schemes = merge_url_schemes(&app_url_schemes, &explicit_apple_schemes);
        // `[permissions]` lowers first; the platform sections below override it.
        let lowered = permissions::lower_permissions(raw.permissions, module_permissions)?;
        let mut usage_descriptions = lowered.usage_descriptions.clone();
        let mut explicit_usage_descriptions = std::collections::BTreeSet::new();
        for (k, v) in raw.apple.usage_descriptions {
            let key = validate_non_empty_label("apple.usage_descriptions", &k)?;
            let val = validate_non_empty_label("apple.usage_descriptions", &v)?;
            explicit_usage_descriptions.insert(key.clone());
            usage_descriptions.insert(key, val);
        }
        let mut entitlements = lowered.entitlements.clone();
        let mut explicit_entitlements = std::collections::BTreeSet::new();
        for (k, v) in raw.apple.entitlements {
            let key = validate_non_empty_label("apple.entitlements", &k)?;
            let validated_val = validate_entitlement_value("apple.entitlements", v)?;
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
            explicit_entitlements.insert(key.clone());
            entitlements.insert(key, validated_val);
        }
        let team_id = raw
            .apple
            .team_id
            .as_deref()
            .map(|v| validate_apple_team_id("apple.team_id", v))
            .transpose()?;
        let dmg = match raw.apple.dmg {
            Some(raw_dmg) => {
                let volume_name = raw_dmg
                    .volume_name
                    .as_deref()
                    .map(|v| validate_non_empty_label("apple.dmg.volume_name", v))
                    .transpose()?;
                let background = raw_dmg
                    .background
                    .as_deref()
                    .map(|v| validate_rel_asset_path("apple.dmg.background", v))
                    .transpose()?;
                Some(AppleDmgSection {
                    volume_name,
                    background,
                    auto_install: raw_dmg.auto_install.unwrap_or(true),
                })
            }
            None => None,
        };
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
                    let val = validate_entitlement_value("apple.app_clip.entitlements", v)?;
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
                    name: clip_name, id: clip_id, executable: clip_exe,
                    associated_domains: clip_domains, invocation_url, package: clip_package,
                    no_default_features: raw_clip.no_default_features, features: clip_features,
                    ephemeral_notifications: raw_clip.ephemeral_notifications,
                    location_confirmation: raw_clip.location_confirmation,
                    url_schemes: clip_url_schemes, entitlements: clip_entitlements,
                    profile: clip_profile, modules: clip_modules, assets: clip_assets,
                })
            }
            None => None,
        };
        let (uses_non_exempt_encryption, export_compliance_code) = resolve_apple_export_compliance(
            raw.apple.uses_non_exempt_encryption,
            raw.apple.export_compliance_code.as_deref(),
        )?;
        let ios_internal = raw.ios.and_then(|s| s.testflight_internal_only);
        let mut resolved_internal: Option<(&'static str, bool)> = None;
        for (field, val) in [
            ("apple.testflight_internal_only", raw.apple.testflight_internal_only),
            ("ios.testflight_internal_only", ios_internal),
            ("package.ios.testflight_internal_only", raw.package.as_ref().and_then(|p| p.ios.testflight_internal_only)),
        ] {
            if let Some(v) = val {
                if let Some((prev, pv)) = resolved_internal && pv != v {
                    return Err(ManifestError::InvalidField {
                        field,
                        reason: format!("contradicts [{prev}]"),
                    });
                }
                resolved_internal = Some((field, v));
            }
        }
        let testflight_internal_only = resolved_internal.is_some_and(|(_, v)| v);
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
            team_id, app_store_id, url_schemes, associated_domains,
            usage_descriptions, explicit_usage_descriptions,
            entitlements, explicit_entitlements,
            uses_non_exempt_encryption, export_compliance_code,
            testflight_internal_only, dmg, app_clip,
        };

        let mut android_permissions = lowered.android_permissions.clone();
        let mut explicit_permissions = std::collections::BTreeSet::new();
        for p in raw.android.permissions {
            let name = validate_non_empty_label("android.permissions", &p)?;
            explicit_permissions.insert(name.clone());
            android_permissions.insert(name, None);
        }
        let permissions = android_permissions
            .into_iter()
            .map(|(name, max_sdk)| AndroidPermission { name, max_sdk })
            .collect();
        if let Some(code) = raw.android.version_code
            && (code == 0 || code > types::MAX_ANDROID_VERSION_CODE)
        {
            return Err(ManifestError::InvalidField {
                field: "android.version_code",
                reason: format!(
                    "must be in Google Play range 1..={}",
                    types::MAX_ANDROID_VERSION_CODE
                ),
            });
        }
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
        let android_updater = updater::parse_android_updater_section(raw.android.updater)?;
        let android = AndroidSection {
            min_sdk,
            target_sdk,
            version_code: raw.android.version_code,
            abis,
            url_schemes: android_url_schemes,
            app_links,
            sha256_cert_fingerprints,
            permissions,
            explicit_permissions,
            features: lowered.android_feature_list(),
            updater: android_updater,
        };
        let windows_section =
            windows::parse_windows_section(raw.windows, lowered.windows_capabilities, &app_url_schemes)?;
        let linux_section = linux::parse_linux_section(raw.linux, &app_url_schemes)?;
        let web_section = web::parse_web_section(raw.web)?;

        let privacy_screen = match raw.app.privacy_screen {
            None => PrivacyScreenMode::Off,
            Some(RawPrivacyScreen::Bool(false)) => PrivacyScreenMode::Off,
            Some(RawPrivacyScreen::Bool(true)) => PrivacyScreenMode::Secure,
            Some(RawPrivacyScreen::Str(s)) => match s.trim() {
                s if is_one_of(s, &["off", "false"]) => PrivacyScreenMode::Off,
                s if is_one_of(s, &["true", "secure"]) => PrivacyScreenMode::Secure,
                s if is_one_of(s, &["recents"]) => PrivacyScreenMode::Recents,
                other => {
                    return Err(ManifestError::InvalidField {
                        field: "app.privacy_screen",
                        reason: format!("unsupported value {other:?}; expected bool, \"secure\", \"recents\", or \"off\""),
                    });
                }
            },
        };
        let storage_exclude = raw.storage.and_then(|s| s.exclude_from_backup);
        let exclude_from_backup = match (raw.app.exclude_from_backup, storage_exclude) {
            (Some(a), Some(b)) if a != b => {
                return Err(ManifestError::InvalidField {
                    field: "storage.exclude_from_backup",
                    reason: "contradicts [app].exclude_from_backup".to_owned(),
                });
            }
            (Some(v), _) | (_, Some(v)) => v,
            (None, None) => false,
        };
        let package_section = package::parse_package_section(raw.package)?;
        if apple.testflight_internal_only
            && package_section.ios.export_method != IosExportMethod::AppStoreConnect
        {
            return Err(ManifestError::InvalidField {
                field: "apple.testflight_internal_only",
                reason: format!(
                    "testflight_internal_only requires [package.ios].export_method = \"app-store-connect\" (got \"{}\")",
                    package_section.ios.export_method.as_str()
                ),
            });
        }
        let build_section = build::parse_build_section(raw.build)?;
        let export_section = export::parse_export_section(raw.export)?;
        let docs_section = docs::parse_docs_section(raw.docs)?;
        let signing_section = signing::parse_signing_section(raw.signing)?;
        let updater_section = updater::parse_updater_section(raw.updater)?;
        let deploy_section = deploy::parse_deploy_section(raw.deploy)?;
        let ui_section = ui::parse_ui_section(raw.ui)?;

        Ok(Self {
            app: AppSection {
                name, id, executable, presence,
                width: raw.app.width, height: raw.app.height,
                multi_scene: raw.app.multi_scene, pip: raw.app.pip,
                shell, icon, url_schemes: app_url_schemes, splash, keyboard_mode,
                frame0_cache: raw.app.frame0_cache.unwrap_or(true),
                privacy_screen,
                exclude_from_backup,
            },
            storage: StorageSection { exclude_from_backup: storage_exclude.unwrap_or(false) },
            build: build_section, assets: assets_section, apple, android,
            windows: windows_section, linux: linux_section, web: web_section,
            export: export_section, docs: docs_section, signing: signing_section,
            package: package_section, updater: updater_section, deploy: deploy_section,
            ui: ui_section,
        })
    }
}

/// Whether `text` is one of `names`, in upper or lower case.
fn is_one_of(text: &str, names: &[&str]) -> bool {
    names.iter().any(|name| text.eq_ignore_ascii_case(name))
}
