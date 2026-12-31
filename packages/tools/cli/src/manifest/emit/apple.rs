//! Apple manifests: macOS / iOS / App Clip `Info.plist`, entitlements, the
//! `apple-app-site-association` file, and the Smart App Banner meta tag.

use std::collections::BTreeMap;

use nativeview_codegen::xml_escape;
use serde_json::{json, Value};

use crate::manifest::{
    EntitlementValue, ManifestAppInfo, ManifestError, NvManifest,
    APPLE_PLIST_KEY_AUTO_INSTALL_FROM_DMG, APPLE_PLIST_KEY_BACKGROUND,
    APPLE_PLIST_KEY_DARK_BACKGROUND, APPLE_PLIST_KEY_DARK_IMAGE,
    APPLE_PLIST_KEY_DISABLE_FRAME0_CACHE, APPLE_PLIST_KEY_HOLD, APPLE_PLIST_KEY_IMAGE,
    APPLE_PLIST_KEY_IMAGE_WIDTH, APPLE_PLIST_KEY_PRIVACY_SCREEN,
    APPLE_PLIST_KEY_STORAGE_EXCLUDE_FROM_BACKUP, IOS_SPLASH_COLOR_NAME, IOS_SPLASH_IMAGE_NAME,
    MACOS_SPLASH_DARK_IMAGE_NAME,
};

fn push_plist_str(out: &mut String, indent: &str, key: &str, val: &str) {
    out.push_str(&format!(
        "{indent}<key>{}</key>\n{indent}<string>{}</string>\n",
        xml_escape(key),
        xml_escape(val)
    ));
}

fn push_plist_bool(out: &mut String, indent: &str, key: &str, val: bool) {
    out.push_str(&format!(
        "{indent}<key>{}</key>\n{indent}<{}/>\n",
        xml_escape(key),
        if val { "true" } else { "false" }
    ));
}

fn push_plist_int(out: &mut String, indent: &str, key: &str, val: u32) {
    out.push_str(&format!("{indent}<key>{}</key>\n{indent}<integer>{val}</integer>\n", xml_escape(key)));
}

fn push_export_compliance_keys(out: &mut String, apple: &crate::manifest::AppleSection) {
    push_plist_bool(out, "  ", "ITSAppUsesNonExemptEncryption", apple.uses_non_exempt_encryption);
    if apple.uses_non_exempt_encryption
        && let Some(code) =
            apple.export_compliance_code.as_deref().map(str::trim).filter(|s| !s.is_empty())
    {
        push_plist_str(out, "  ", "ITSEncryptionExportComplianceCode", code);
    }
}

fn push_app_privacy_and_storage_keys(out: &mut String, manifest: &NvManifest) {
    if !manifest.app.frame0_cache {
        push_plist_bool(out, "  ", APPLE_PLIST_KEY_DISABLE_FRAME0_CACHE, true);
    }
    if manifest.app.privacy_screen.is_enabled() {
        push_plist_bool(out, "  ", APPLE_PLIST_KEY_PRIVACY_SCREEN, true);
    }
    if manifest.resolved_storage_exclude_from_backup() {
        push_plist_bool(out, "  ", APPLE_PLIST_KEY_STORAGE_EXCLUDE_FROM_BACKUP, true);
    }
}

fn push_url_types(out: &mut String, bundle_id: &str, schemes: &[String]) {
    if schemes.is_empty() {
        return;
    }
    out.push_str("  <key>CFBundleURLTypes</key>\n  <array>\n    <dict>\n");
    push_plist_str(out, "      ", "CFBundleTypeRole", "Editor");
    push_plist_str(out, "      ", "CFBundleURLName", bundle_id);
    out.push_str("      <key>CFBundleURLSchemes</key>\n      <array>\n");
    for s in schemes {
        out.push_str(&format!("        <string>{}</string>\n", xml_escape(s)));
    }
    out.push_str("      </array>\n    </dict>\n  </array>\n");
}

pub(super) fn emit_macos_info_plist(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    bundle_id_override: Option<&str>,
    auto_install_from_dmg: bool,
) -> String {
    let display_name = manifest.resolved_name(info);
    let bundle_id = bundle_id_override
        .map(str::to_owned)
        .unwrap_or_else(|| manifest.resolved_id(info));
    let executable = manifest.resolved_executable(info);

    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n",
    );
    push_plist_str(&mut out, "  ", "CFBundleDevelopmentRegion", "en");
    push_plist_str(&mut out, "  ", "CFBundleDisplayName", &display_name);
    push_plist_str(&mut out, "  ", "CFBundleExecutable", &executable);
    push_plist_str(&mut out, "  ", "CFBundleIdentifier", &bundle_id);
    push_plist_str(&mut out, "  ", "CFBundleInfoDictionaryVersion", "6.0");
    push_plist_str(&mut out, "  ", "CFBundleName", &display_name);
    push_plist_str(&mut out, "  ", "CFBundlePackageType", "APPL");
    push_plist_str(&mut out, "  ", "CFBundleShortVersionString", &info.package_version);
    push_plist_str(&mut out, "  ", "CFBundleVersion", &info.package_version);
    if manifest.app.icon.is_some() {
        push_plist_str(&mut out, "  ", "CFBundleIconFile", crate::manifest::MACOS_ICON_FILE);
    }
    push_plist_str(&mut out, "  ", "LSMinimumSystemVersion", &manifest.apple.min_macos);
    push_plist_bool(&mut out, "  ", "NSHighResolutionCapable", true);
    if manifest.app.presence.requires_macos_ls_ui_element() {
        push_plist_bool(&mut out, "  ", "LSUIElement", true);
        push_plist_bool(&mut out, "  ", "NSSupportsAutomaticTermination", false);
    }
    push_plist_str(&mut out, "  ", "NvPresence", manifest.app.presence.as_str());
    if auto_install_from_dmg {
        push_plist_bool(&mut out, "  ", APPLE_PLIST_KEY_AUTO_INSTALL_FROM_DMG, true);
    }
    push_export_compliance_keys(&mut out, &manifest.apple);
    push_app_privacy_and_storage_keys(&mut out, manifest);
    if let Some(w) = manifest.app.width {
        push_plist_int(&mut out, "  ", "NvWindowWidth", w);
    }
    if let Some(h) = manifest.app.height {
        push_plist_int(&mut out, "  ", "NvWindowHeight", h);
    }
    if let Some(splash) = &manifest.app.splash {
        push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_BACKGROUND, &splash.background);
        if let Some(dark_bg) = &splash.dark_background {
            push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_DARK_BACKGROUND, dark_bg);
        }
        push_plist_int(&mut out, "  ", APPLE_PLIST_KEY_IMAGE_WIDTH, splash.image_width);
        push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_HOLD, splash.hold.as_str());
        if splash.image.is_some() {
            push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_IMAGE, IOS_SPLASH_IMAGE_NAME);
        }
        if splash.dark_image.is_some() {
            push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_DARK_IMAGE, MACOS_SPLASH_DARK_IMAGE_NAME);
        }
    }
    push_url_types(&mut out, &bundle_id, &manifest.apple.url_schemes);
    for (k, v) in &manifest.apple.usage_descriptions {
        push_plist_str(&mut out, "  ", k, v);
    }
    out.push_str("</dict>\n</plist>\n");
    out
}

pub(crate) fn validate_apple_version(
    field: &'static str,
    raw: &str,
) -> Result<String, ManifestError> {
    let trimmed = raw.trim();
    let parts: Vec<&str> = trimmed.split('.').collect();
    if parts.is_empty()
        || parts.len() > 3
        || parts.iter().any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err(ManifestError::InvalidField {
            field,
            reason: format!(
                "invalid Apple OS version '{raw}' (expected dotted numeric like '17.0' or '13.5.1')"
            ),
        });
    }
    Ok(trimmed.to_owned())
}

pub(super) fn emit_ios_info_plist(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    include_pairing_defaults: bool,
) -> String {
    let display_name = manifest.resolved_name(info);
    let bundle_id = manifest.resolved_id(info);
    let executable = manifest.resolved_executable(info);

    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n",
    );
    push_plist_str(&mut out, "  ", "CFBundleDevelopmentRegion", "en");
    push_plist_str(&mut out, "  ", "CFBundleDisplayName", &display_name);
    push_plist_str(&mut out, "  ", "CFBundleExecutable", &executable);
    push_plist_str(&mut out, "  ", "CFBundleIdentifier", &bundle_id);
    push_plist_str(&mut out, "  ", "CFBundleInfoDictionaryVersion", "6.0");
    push_plist_str(&mut out, "  ", "CFBundleName", &display_name);
    push_plist_str(&mut out, "  ", "CFBundlePackageType", "APPL");
    push_plist_str(&mut out, "  ", "CFBundleShortVersionString", &info.package_version);
    push_plist_str(&mut out, "  ", "CFBundleVersion", &info.package_version);
    push_plist_bool(&mut out, "  ", "LSRequiresIPhoneOS", true);
    push_plist_str(&mut out, "  ", "MinimumOSVersion", &manifest.apple.min_ios);
    if manifest.app.keyboard_mode != nativeview_abi::KeyboardMode::Auto {
        push_plist_str(
            &mut out,
            "  ",
            nativeview_abi::keyboard::APPLE_PLIST_KEY_KEYBOARD_MODE,
            manifest.app.keyboard_mode.name(),
        );
    }
    push_export_compliance_keys(&mut out, &manifest.apple);
    push_app_privacy_and_storage_keys(&mut out, manifest);
    if let Some(splash) = &manifest.app.splash {
        out.push_str("  <key>UILaunchScreen</key>\n  <dict>\n");
        push_plist_str(&mut out, "    ", "UIColorName", IOS_SPLASH_COLOR_NAME);
        if splash.has_any_image() {
            push_plist_str(&mut out, "    ", "UIImageName", IOS_SPLASH_IMAGE_NAME);
        }
        push_plist_bool(&mut out, "    ", "UIImageRespectsSafeAreaInsets", false);
        out.push_str("  </dict>\n");
        push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_BACKGROUND, &splash.background);
        if let Some(dark_bg) = &splash.dark_background {
            push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_DARK_BACKGROUND, dark_bg);
        }
        push_plist_int(&mut out, "  ", APPLE_PLIST_KEY_IMAGE_WIDTH, splash.image_width);
        push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_HOLD, splash.hold.as_str());
        if splash.has_any_image() {
            push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_IMAGE, IOS_SPLASH_IMAGE_NAME);
        }
    } else {
        out.push_str("  <key>UILaunchScreen</key>\n  <dict/>\n");
    }
    out.push_str(
        "  <key>UIDeviceFamily</key>\n\
         \x20 <array>\n\
         \x20   <integer>1</integer>\n\
         \x20   <integer>2</integer>\n\
         \x20 </array>\n\
         \x20 <key>UIApplicationSupportsIndirectInputEvents</key>\n\
         \x20 <true/>\n\
         \x20 <key>UISupportedInterfaceOrientations</key>\n\
         \x20 <array>\n\
         \x20   <string>UIInterfaceOrientationPortrait</string>\n\
         \x20   <string>UIInterfaceOrientationPortraitUpsideDown</string>\n\
         \x20   <string>UIInterfaceOrientationLandscapeLeft</string>\n\
         \x20   <string>UIInterfaceOrientationLandscapeRight</string>\n\
         \x20 </array>\n\
         \x20 <key>UIViewControllerBasedStatusBarAppearance</key>\n\
         \x20 <true/>\n",
    );
    out.push_str("  <key>UIApplicationSceneManifest</key>\n  <dict>\n");
    push_plist_bool(&mut out, "    ", "UIApplicationSupportsMultipleScenes", manifest.app.multi_scene);
    out.push_str(
        "    <key>UISceneConfigurations</key>\n\
         \x20   <dict>\n\
         \x20     <key>UIWindowSceneSessionRoleApplication</key>\n\
         \x20     <array>\n\
         \x20       <dict>\n\
         \x20         <key>UISceneConfigurationName</key>\n\
         \x20         <string>Default Configuration</string>\n\
         \x20         <key>UISceneDelegateClassName</key>\n\
         \x20         <string>NvIosSceneDelegate</string>\n\
         \x20       </dict>\n\
         \x20     </array>\n\
         \x20   </dict>\n\
         \x20 </dict>\n",
    );
    let mut schemes = manifest.apple.url_schemes.clone();
    if include_pairing_defaults && !schemes.iter().any(|s| s.eq_ignore_ascii_case("nv")) {
        schemes.push("nv".to_owned());
    }
    push_url_types(&mut out, &bundle_id, &schemes);
    if include_pairing_defaults
        && !manifest.apple.usage_descriptions.contains_key("NSLocalNetworkUsageDescription")
    {
        push_plist_str(
            &mut out,
            "  ",
            "NSLocalNetworkUsageDescription",
            "NV iOS Shell connects to a paired local NV host over the local network for live UI streaming.",
        );
    }
    for (k, v) in &manifest.apple.usage_descriptions {
        push_plist_str(&mut out, "  ", k, v);
    }
    out.push_str("</dict>\n</plist>\n");
    out
}

fn is_ios_compatible_entitlement(key: &str) -> bool {
    if key == "com.apple.application-identifier" {
        return false;
    }
    !key.starts_with("com.apple.security.") || key == "com.apple.security.application-groups"
}

fn expand_apple_entitlement_prefixes(raw: &str, team_id: Option<&str>) -> String {
    let Some(tid) = team_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return raw.to_owned();
    };
    let prefix = format!("{tid}.");
    raw.replace("$(AppIdentifierPrefix)", &prefix)
        .replace("$(TeamIdentifierPrefix)", &prefix)
}

pub(super) fn emit_ios_app_clip_info_plist(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    include_pairing_defaults: bool,
) -> Option<String> {
    let clip = manifest.apple.app_clip.as_ref()?;
    let display_name = manifest.resolved_app_clip_name(info);
    let bundle_id = manifest.resolved_app_clip_id(info);
    let executable = manifest.resolved_app_clip_executable(info);

    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n",
    );
    push_plist_str(&mut out, "  ", "CFBundleDevelopmentRegion", "en");
    push_plist_str(&mut out, "  ", "CFBundleDisplayName", &display_name);
    push_plist_str(&mut out, "  ", "CFBundleExecutable", &executable);
    push_plist_str(&mut out, "  ", "CFBundleIdentifier", &bundle_id);
    push_plist_str(&mut out, "  ", "CFBundleInfoDictionaryVersion", "6.0");
    push_plist_str(&mut out, "  ", "CFBundleName", &display_name);
    push_plist_str(&mut out, "  ", "CFBundlePackageType", "APPL");
    push_plist_str(&mut out, "  ", "CFBundleShortVersionString", &info.package_version);
    push_plist_str(&mut out, "  ", "CFBundleVersion", &info.package_version);
    push_plist_bool(&mut out, "  ", "LSRequiresIPhoneOS", true);
    push_plist_str(&mut out, "  ", "MinimumOSVersion", &manifest.apple.min_ios);
    if manifest.app.keyboard_mode != nativeview_abi::KeyboardMode::Auto {
        push_plist_str(
            &mut out,
            "  ",
            nativeview_abi::keyboard::APPLE_PLIST_KEY_KEYBOARD_MODE,
            manifest.app.keyboard_mode.name(),
        );
    }
    push_export_compliance_keys(&mut out, &manifest.apple);
    push_app_privacy_and_storage_keys(&mut out, manifest);
    out.push_str("  <key>NSAppClip</key>\n  <dict>\n");
    push_plist_bool(
        &mut out,
        "    ",
        "NSAppClipRequestEphemeralUserNotification",
        clip.ephemeral_notifications,
    );
    push_plist_bool(
        &mut out,
        "    ",
        "NSAppClipRequestLocationConfirmation",
        clip.location_confirmation,
    );
    out.push_str("  </dict>\n");
    if let Some(splash) = &manifest.app.splash {
        out.push_str("  <key>UILaunchScreen</key>\n  <dict>\n");
        push_plist_str(&mut out, "    ", "UIColorName", IOS_SPLASH_COLOR_NAME);
        if splash.has_any_image() {
            push_plist_str(&mut out, "    ", "UIImageName", IOS_SPLASH_IMAGE_NAME);
        }
        push_plist_bool(&mut out, "    ", "UIImageRespectsSafeAreaInsets", false);
        out.push_str("  </dict>\n");
        push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_BACKGROUND, &splash.background);
        if let Some(dark_bg) = &splash.dark_background {
            push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_DARK_BACKGROUND, dark_bg);
        }
        push_plist_int(&mut out, "  ", APPLE_PLIST_KEY_IMAGE_WIDTH, splash.image_width);
        push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_HOLD, splash.hold.as_str());
        if splash.has_any_image() {
            push_plist_str(&mut out, "  ", APPLE_PLIST_KEY_IMAGE, IOS_SPLASH_IMAGE_NAME);
        }
    } else {
        out.push_str("  <key>UILaunchScreen</key>\n  <dict/>\n");
    }
    out.push_str(
        "  <key>UIDeviceFamily</key>\n\
         \x20 <array>\n\
         \x20   <integer>1</integer>\n\
         \x20   <integer>2</integer>\n\
         \x20 </array>\n\
         \x20 <key>UIApplicationSupportsIndirectInputEvents</key>\n\
         \x20 <true/>\n\
         \x20 <key>UISupportedInterfaceOrientations</key>\n\
         \x20 <array>\n\
         \x20   <string>UIInterfaceOrientationPortrait</string>\n\
         \x20   <string>UIInterfaceOrientationPortraitUpsideDown</string>\n\
         \x20   <string>UIInterfaceOrientationLandscapeLeft</string>\n\
         \x20   <string>UIInterfaceOrientationLandscapeRight</string>\n\
         \x20 </array>\n\
         \x20 <key>UIViewControllerBasedStatusBarAppearance</key>\n\
         \x20 <true/>\n\
         \x20 <key>UIApplicationSceneManifest</key>\n\
         \x20 <dict>\n\
         \x20   <key>UIApplicationSupportsMultipleScenes</key>\n\
         \x20   <false/>\n\
         \x20   <key>UISceneConfigurations</key>\n\
         \x20   <dict>\n\
         \x20     <key>UIWindowSceneSessionRoleApplication</key>\n\
         \x20     <array>\n\
         \x20       <dict>\n\
         \x20         <key>UISceneConfigurationName</key>\n\
         \x20         <string>Default Configuration</string>\n\
         \x20         <key>UISceneDelegateClassName</key>\n\
         \x20         <string>NvIosSceneDelegate</string>\n\
         \x20       </dict>\n\
         \x20     </array>\n\
         \x20   </dict>\n\
         \x20 </dict>\n",
    );
    let mut schemes = clip.url_schemes.clone();
    if include_pairing_defaults && !schemes.iter().any(|s| s.eq_ignore_ascii_case("nv")) {
        schemes.push("nv".to_owned());
    }
    push_url_types(&mut out, &bundle_id, &schemes);
    for (k, v) in &manifest.apple.usage_descriptions {
        push_plist_str(&mut out, "  ", k, v);
    }
    out.push_str("</dict>\n</plist>\n");
    Some(out)
}

fn render_entitlements_map(
    entries: &BTreeMap<String, EntitlementValue>,
    team_id: Option<&str>,
) -> Option<String> {
    if entries.is_empty() {
        return None;
    }
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n",
    );
    for (k, v) in entries {
        match v {
            EntitlementValue::Bool(b) => push_plist_bool(&mut out, "  ", k, *b),
            EntitlementValue::String(s) => {
                let expanded = expand_apple_entitlement_prefixes(s, team_id);
                push_plist_str(&mut out, "  ", k, &expanded);
            }
            EntitlementValue::Array(items) => {
                out.push_str(&format!("  <key>{}</key>\n  <array>\n", xml_escape(k)));
                for item in items {
                    let expanded = expand_apple_entitlement_prefixes(item, team_id);
                    out.push_str(&format!("    <string>{}</string>\n", xml_escape(&expanded)));
                }
                out.push_str("  </array>\n");
            }
        }
    }
    out.push_str("</dict>\n</plist>\n");
    Some(out)
}

fn merge_associated_domains(
    entries: &mut BTreeMap<String, EntitlementValue>,
    domains: &[String],
) {
    if domains.is_empty() {
        return;
    }
    let mut merged = match entries.get("com.apple.developer.associated-domains") {
        Some(EntitlementValue::Array(existing)) => existing.clone(),
        _ => Vec::new(),
    };
    for d in domains {
        if !merged.contains(d) {
            merged.push(d.clone());
        }
    }
    entries.insert(
        "com.apple.developer.associated-domains".to_owned(),
        EntitlementValue::Array(merged),
    );
}

pub(super) fn emit_apple_entitlements_plist(
    manifest: &NvManifest,
    ios_only: bool,
    team_id: Option<&str>,
) -> Option<String> {
    let mut entries: BTreeMap<String, EntitlementValue> = manifest
        .apple
        .entitlements
        .iter()
        .filter(|(k, _)| !ios_only || is_ios_compatible_entitlement(k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if ios_only {
        merge_associated_domains(&mut entries, &manifest.apple.associated_domains);
    }
    render_entitlements_map(&entries, team_id)
}

pub(super) fn emit_ios_app_clip_entitlements_plist(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    team_id: Option<&str>,
) -> Option<String> {
    let clip = manifest.apple.app_clip.as_ref()?;
    let mut entries: BTreeMap<String, EntitlementValue> = clip
        .entitlements
        .iter()
        .filter(|(k, _)| is_ios_compatible_entitlement(k))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let parent_id = manifest.resolved_id(info);
    entries.insert(
        "com.apple.developer.on-demand-install-capable".to_owned(),
        EntitlementValue::Bool(true),
    );
    entries.insert(
        "com.apple.developer.parent-application-identifiers".to_owned(),
        EntitlementValue::Array(vec![format!("$(AppIdentifierPrefix){parent_id}")]),
    );
    merge_associated_domains(&mut entries, &clip.associated_domains);
    render_entitlements_map(&entries, team_id)
}

pub(super) fn emit_apple_app_site_association(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    team_id: &str,
) -> Option<String> {
    let tid = team_id.trim();
    if tid.is_empty() {
        return None;
    }
    let mut root = serde_json::Map::new();
    let has_applinks = manifest
        .apple
        .associated_domains
        .iter()
        .any(|d| d.starts_with("applinks:"));
    if has_applinks {
        let app_id = format!("{tid}.{}", manifest.resolved_id(info));
        root.insert(
            "applinks".to_owned(),
            json!({
                "details": [{
                    "appIDs": [app_id],
                    "components": [{ "/": "/*" }]
                }]
            }),
        );
    }
    if manifest.apple.app_clip.is_some() {
        let clip_id = format!("{tid}.{}", manifest.resolved_app_clip_id(info));
        root.insert(
            "appclips".to_owned(),
            json!({
                "apps": [clip_id]
            }),
        );
    }
    if root.is_empty() {
        return None;
    }
    serde_json::to_string_pretty(&Value::Object(root)).ok().map(|mut s| {
        s.push('\n');
        s
    })
}

pub(super) fn emit_apple_smart_app_banner_meta(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Option<String> {
    let app_store_id = manifest.apple.app_store_id.as_deref()?;
    if manifest.apple.app_clip.is_some() {
        let clip_id = manifest.resolved_app_clip_id(info);
        Some(format!(
            "<meta name=\"apple-itunes-app\" content=\"app-id={app_store_id}, app-clip-bundle-id={clip_id}, app-clip-display=card\">"
        ))
    } else {
        Some(format!(
            "<meta name=\"apple-itunes-app\" content=\"app-id={app_store_id}\">"
        ))
    }
}
