//! Deterministic XML & JSON platform manifest emitters for [`super::NvManifest`].

use std::collections::BTreeMap;

use nativeview_codegen::xml_escape;
use serde_json::{json, Value};

use super::{
    sanitize_android_package_id, validate_non_empty_label, validate_rel_asset_path, AndroidShell,
    EntitlementValue, ManifestAppInfo, ManifestError, NvManifest, ANDROID_DEFAULT_THEME,
    ANDROID_META_BACKGROUND, ANDROID_META_DARK_BACKGROUND, ANDROID_META_HOLD,
    ANDROID_META_IMAGE_WIDTH, ANDROID_SPLASH_THEME, APPLE_PLIST_KEY_AUTO_INSTALL_FROM_DMG,
    APPLE_PLIST_KEY_BACKGROUND, APPLE_PLIST_KEY_DARK_BACKGROUND, APPLE_PLIST_KEY_DARK_IMAGE,
    APPLE_PLIST_KEY_HOLD, APPLE_PLIST_KEY_IMAGE, APPLE_PLIST_KEY_IMAGE_WIDTH,
    IOS_SPLASH_COLOR_NAME, IOS_SPLASH_IMAGE_NAME, MACOS_SPLASH_DARK_IMAGE_NAME, WebSection,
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
        push_plist_str(&mut out, "  ", "CFBundleIconFile", super::MACOS_ICON_FILE);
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

pub(super) fn validate_apple_version(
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

pub(super) fn emit_android_asset_links(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Option<String> {
    if manifest.android.app_links.is_empty() || manifest.android.sha256_cert_fingerprints.is_empty() {
        return None;
    }
    let package_name = manifest
        .resolved_android_id(info)
        .unwrap_or_else(|_| sanitize_android_package_id(&manifest.resolved_id(info)));
    let doc = json!([{
        "relation": ["delegate_permission/common.handle_all_urls"],
        "target": {
            "namespace": "android_app",
            "package_name": package_name,
            "sha256_cert_fingerprints": manifest.android.sha256_cert_fingerprints,
        }
    }]);
    serde_json::to_string_pretty(&doc).ok().map(|mut s| {
        s.push('\n');
        s
    })
}

pub(super) fn emit_android_manifest_xml(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
    shell: AndroidShell,
) -> String {
    let app_label = xml_escape(&manifest.resolved_name(info));
    let resizeable = manifest.app.multi_scene || manifest.app.pip;
    // INTERNET is always requested: dev builds stream UI from the host over the network.
    let mut perms: BTreeMap<&str, Option<u32>> = BTreeMap::new();
    perms.insert("android.permission.INTERNET", None);
    for p in &manifest.android.permissions {
        perms.insert(p.name.as_str(), p.max_sdk);
    }

    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    match shell {
        AndroidShell::Compose => {
            out.push_str("<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n");
        }
        AndroidShell::View => {
            let android_id = manifest
                .resolved_android_id(info)
                .unwrap_or_else(|_| sanitize_android_package_id(&manifest.resolved_id(info)));
            let pkg = xml_escape(&android_id);
            let ver = xml_escape(&info.package_version);
            out.push_str(&format!(
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\"\n\
                 \x20   package=\"{pkg}\"\n\
                 \x20   android:versionCode=\"1\"\n\
                 \x20   android:versionName=\"{ver}\">\n\
                 \x20   <uses-sdk\n\
                 \x20       android:minSdkVersion=\"{}\"\n\
                 \x20       android:targetSdkVersion=\"{}\" />\n",
                manifest.android.min_sdk, manifest.android.target_sdk,
            ));
        }
    }
    for (perm, max_sdk) in perms {
        let max_sdk = max_sdk.map(|v| format!(" android:maxSdkVersion=\"{v}\"")).unwrap_or_default();
        out.push_str(&format!(
            "    <uses-permission android:name=\"{}\"{max_sdk} />\n",
            xml_escape(perm)
        ));
    }
    for feature in &manifest.android.features {
        out.push_str(&format!(
            "    <uses-feature android:name=\"{}\" android:required=\"{}\" />\n",
            xml_escape(&feature.name),
            feature.required
        ));
    }
    out.push_str(
        "    <queries>\n\
         \x20       <intent>\n\
         \x20           <action android:name=\"android.intent.action.VIEW\" />\n\
         \x20           <category android:name=\"android.intent.category.BROWSABLE\" />\n\
         \x20           <data android:scheme=\"https\" />\n\
         \x20       </intent>\n\
         \x20       <intent>\n\
         \x20           <action android:name=\"android.intent.action.VIEW\" />\n\
         \x20           <category android:name=\"android.intent.category.BROWSABLE\" />\n\
         \x20           <data android:scheme=\"http\" />\n\
         \x20       </intent>\n\
         \x20       <intent>\n\
         \x20           <action android:name=\"android.support.customtabs.action.CustomTabsService\" />\n\
         \x20       </intent>\n\
         \x20       <intent>\n\
         \x20           <action android:name=\"android.intent.action.SEND\" />\n\
         \x20           <data android:mimeType=\"*/*\" />\n\
         \x20       </intent>\n\
         \x20       <intent>\n\
         \x20           <action android:name=\"android.intent.action.SEND_MULTIPLE\" />\n\
         \x20           <data android:mimeType=\"*/*\" />\n\
         \x20       </intent>\n\
         \x20   </queries>\n",
    );
    let activity_name = match shell {
        AndroidShell::Compose => ".MainActivity",
        AndroidShell::View => "io.github.nativeview.android.NvMainActivity",
    };
    let app_theme = if manifest.app.splash.is_some() {
        ANDROID_SPLASH_THEME
    } else {
        ANDROID_DEFAULT_THEME
    };
    let icon = if manifest.app.icon.is_some() {
        format!("        android:icon=\"@mipmap/{}\"\n", super::ANDROID_LAUNCHER_ICON)
    } else {
        String::new()
    };
    out.push_str(&format!(
        "    <application\n\
         {icon}\
         \x20       android:allowBackup=\"false\"\n\
         \x20       android:label=\"{app_label}\"\n\
         \x20       android:extractNativeLibs=\"true\"\n\
         \x20       android:hardwareAccelerated=\"true\"\n\
         \x20       android:enableOnBackInvokedCallback=\"true\"\n\
         \x20       android:theme=\"{app_theme}\">\n"
    ));
    if let Some(splash) = &manifest.app.splash {
        out.push_str(&format!(
            "        <meta-data\n\
             \x20           android:name=\"{ANDROID_META_HOLD}\"\n\
             \x20           android:value=\"{}\" />\n\
             \x20       <meta-data\n\
             \x20           android:name=\"{ANDROID_META_BACKGROUND}\"\n\
             \x20           android:value=\"{}\" />\n",
            xml_escape(splash.hold.as_str()),
            xml_escape(&splash.background),
        ));
        if let Some(dark_bg) = &splash.dark_background {
            out.push_str(&format!(
                "        <meta-data\n\
                 \x20           android:name=\"{ANDROID_META_DARK_BACKGROUND}\"\n\
                 \x20           android:value=\"{}\" />\n",
                xml_escape(dark_bg),
            ));
        }
        out.push_str(&format!(
            "        <meta-data\n\
             \x20           android:name=\"{ANDROID_META_IMAGE_WIDTH}\"\n\
             \x20           android:value=\"{}\" />\n",
            splash.image_width,
        ));
    }
    let launch_mode_attr =
        if !manifest.android.url_schemes.is_empty() || !manifest.android.app_links.is_empty() {
            "\n            android:launchMode=\"singleTask\""
        } else {
            ""
        };
    out.push_str(&format!(
        "        <activity\n\
         \x20           android:name=\"{activity_name}\"\n\
         \x20           android:exported=\"true\"{launch_mode_attr}\n\
         \x20           android:windowSoftInputMode=\"adjustNothing|stateHidden\"\n\
         \x20           android:resizeableActivity=\"{}\"\n\
         \x20           android:supportsPictureInPicture=\"{}\"",
        if resizeable { "true" } else { "false" },
        if manifest.app.pip { "true" } else { "false" },
    ));
    match shell {
        AndroidShell::View => {
            out.push_str(
                "\n            android:configChanges=\"orientation|screenSize|smallestScreenSize|screenLayout|keyboardHidden|density\"",
            );
        }
        AndroidShell::Compose if manifest.app.pip => {
            out.push_str(
                "\n            android:configChanges=\"screenSize|smallestScreenSize|screenLayout|orientation\"",
            );
        }
        AndroidShell::Compose => {}
    }
    out.push_str(
        ">\n\
         \x20           <intent-filter>\n\
         \x20               <action android:name=\"android.intent.action.MAIN\" />\n\
         \x20               <category android:name=\"android.intent.category.LAUNCHER\" />\n\
         \x20           </intent-filter>\n",
    );
    for scheme in &manifest.android.url_schemes {
        out.push_str(&format!(
            "            <intent-filter>\n\
             \x20               <action android:name=\"android.intent.action.VIEW\" />\n\
             \x20               <category android:name=\"android.intent.category.DEFAULT\" />\n\
             \x20               <category android:name=\"android.intent.category.BROWSABLE\" />\n\
             \x20               <data android:scheme=\"{}\" />\n\
             \x20           </intent-filter>\n",
            xml_escape(scheme),
        ));
    }
    for link in &manifest.android.app_links {
        let verify_attr = if link.auto_verify { " android:autoVerify=\"true\"" } else { "" };
        let path_attr = link
            .path_prefix
            .as_deref()
            .map(|p| format!(" android:pathPrefix=\"{}\"", xml_escape(p)))
            .unwrap_or_default();
        out.push_str(&format!(
            "            <intent-filter{verify_attr}>\n\
             \x20               <action android:name=\"android.intent.action.VIEW\" />\n\
             \x20               <category android:name=\"android.intent.category.DEFAULT\" />\n\
             \x20               <category android:name=\"android.intent.category.BROWSABLE\" />\n\
             \x20               <data android:scheme=\"{}\" android:host=\"{}\"{path_attr} />\n\
             \x20           </intent-filter>\n",
            xml_escape(&link.scheme),
            xml_escape(&link.host),
        ));
    }
    out.push_str(
        "        </activity>\n\
         \x20   </application>\n\
         </manifest>\n",
    );
    out
}

fn sanitize_mv3_version(raw: &str) -> Result<String, ManifestError> {
    let base = raw.trim().split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = base.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return Err(ManifestError::InvalidField {
            field: "package.version",
            reason: "MV3 version must have 1 to 4 numeric segments (0..=65535)".to_owned(),
        });
    }
    for part in &parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) || part.parse::<u16>().is_err() {
            return Err(ManifestError::InvalidField {
                field: "package.version",
                reason: format!("invalid MV3 version segment '{part}' in '{raw}'"),
            });
        }
    }
    Ok(base.to_owned())
}

pub(super) fn emit_web_mv3_manifest_json(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<String, ManifestError> {
    let ext = manifest.web.extension.as_ref().ok_or_else(|| ManifestError::InvalidField {
        field: "web.extension",
        reason: "cannot emit MV3 manifest.json without [web.extension]".to_owned(),
    })?;
    let name = match ext.name.as_deref() {
        Some(n) => validate_non_empty_label("web.extension.name", n)?,
        None => validate_non_empty_label("app.name", &manifest.resolved_name(info))?,
    };
    let version = sanitize_mv3_version(&info.package_version)?;
    let popup = validate_rel_asset_path("web.extension.popup", &ext.popup)?;
    let service_worker = validate_rel_asset_path("web.extension.service_worker", &ext.service_worker)?;
    let mut doc: Value = json!({
        "manifest_version": 3,
        "name": name,
        "version": version,
        "action": {
            "default_popup": popup,
        },
        "background": {
            "service_worker": service_worker,
            "type": "module",
        },
        "content_security_policy": {
            "extension_pages": "script-src 'self' 'wasm-unsafe-eval'; object-src 'self'",
        },
    });
    if manifest.app.icon.is_some() {
        let icons = WebSection::EXTENSION_ICON_SIZES.into_iter()
            .map(|side| (side.to_string(), Value::String(WebSection::icon_filename(side))))
            .collect::<serde_json::Map<_, _>>();
        doc["action"]["default_icon"] = Value::Object(icons.clone());
        doc["icons"] = Value::Object(icons);
    }
    serde_json::to_string_pretty(&doc)
        .map(|s| s + "\n")
        .map_err(|e| ManifestError::InvalidField { field: "manifest.json", reason: e.to_string() })
}

pub(super) fn emit_web_pwa_manifest_json(
    manifest: &NvManifest,
    info: &ManifestAppInfo,
) -> Result<String, ManifestError> {
    let name = validate_non_empty_label("app.name", &manifest.resolved_name(info))?;
    let mut obj = serde_json::Map::new();
    obj.insert("name".to_owned(), Value::String(name.clone()));
    obj.insert("short_name".to_owned(), Value::String(name));
    obj.insert("display".to_owned(), Value::String("standalone".to_owned()));
    obj.insert("start_url".to_owned(), Value::String(".".to_owned()));
    if manifest.app.icon.is_some() {
        let icons = WebSection::PWA_ICON_SIZES.map(|side| json!({
            "src": WebSection::icon_filename(side),
            "sizes": format!("{side}x{side}"),
            "type": "image/png",
        }));
        obj.insert("icons".to_owned(), Value::Array(icons.into()));
    }
    if let Some(splash) = &manifest.app.splash {
        obj.insert("background_color".to_owned(), Value::String(splash.background.clone()));
        obj.insert("theme_color".to_owned(), Value::String(splash.background.clone()));
    }
    serde_json::to_string_pretty(&Value::Object(obj))
        .map(|s| s + "\n")
        .map_err(|e| ManifestError::InvalidField {
            field: "manifest.webmanifest",
            reason: e.to_string(),
        })
}
