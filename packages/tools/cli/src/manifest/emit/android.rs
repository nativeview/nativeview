//! Android manifests: `AndroidManifest.xml` and the `assetlinks.json` Digital Asset Links file.

use std::collections::BTreeMap;

use nativeview_codegen::xml_escape;
use serde_json::json;

use crate::manifest::{
    sanitize_android_package_id, AndroidShell, AndroidUpdaterDistribution, ManifestAppInfo,
    ManifestError, NvManifest, ANDROID_DEFAULT_THEME, ANDROID_META_BACKGROUND,
    ANDROID_META_DARK_BACKGROUND, ANDROID_META_HOLD, ANDROID_META_IMAGE_WIDTH,
    ANDROID_META_PRIVACY_SCREEN, ANDROID_SPLASH_THEME,
};

const REQUEST_INSTALL_PACKAGES_PERMISSION: &str = "android.permission.REQUEST_INSTALL_PACKAGES";

pub(super) fn validate_android_play_compliance(manifest: &NvManifest) -> Result<(), ManifestError> {
    if manifest.android.updater.distribution == AndroidUpdaterDistribution::Play
        && manifest.android.permissions.iter().any(|p| {
            p.name.eq_ignore_ascii_case(REQUEST_INSTALL_PACKAGES_PERMISSION)
                || p.name.eq_ignore_ascii_case("REQUEST_INSTALL_PACKAGES")
        })
    {
        return Err(ManifestError::InvalidField {
            field: "android.permissions",
            reason: "android.permission.REQUEST_INSTALL_PACKAGES is forbidden when [android.updater].distribution = \"play\" (Google Play policy rejects sideloading apps); remove the permission or set [android.updater] distribution = \"direct\" for non-Play builds".to_owned(),
        });
    }
    Ok(())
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
) -> Result<String, ManifestError> {
    validate_android_play_compliance(manifest)?;
    let app_label = xml_escape(&manifest.resolved_name(info));
    let resizeable = manifest.app.multi_scene || manifest.app.pip;
    // INTERNET is always requested: dev builds stream UI from the host over the network.
    let mut perms: BTreeMap<&str, Option<u32>> = BTreeMap::new();
    perms.insert("android.permission.INTERNET", None);
    for p in &manifest.android.permissions {
        perms.insert(p.name.as_str(), p.max_sdk);
    }

    let mut out = String::from("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n");
    let view_pkg = match shell {
        AndroidShell::Compose => {
            out.push_str("<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\">\n");
            None
        }
        AndroidShell::View => {
            let android_id = manifest
                .resolved_android_id(info)
                .unwrap_or_else(|_| sanitize_android_package_id(&manifest.resolved_id(info)));
            let pkg = xml_escape(&android_id);
            let version_code = manifest.resolved_android_version_code(info)?;
            let ver = xml_escape(&info.package_version);
            out.push_str(&format!(
                "<manifest xmlns:android=\"http://schemas.android.com/apk/res/android\"\n\
                 \x20   package=\"{pkg}\"\n\
                 \x20   android:versionCode=\"{version_code}\"\n\
                 \x20   android:versionName=\"{ver}\">\n\
                 \x20   <uses-sdk\n\
                 \x20       android:minSdkVersion=\"{}\"\n\
                 \x20       android:targetSdkVersion=\"{}\" />\n",
                manifest.android.min_sdk, manifest.android.target_sdk,
            ));
            Some(pkg)
        }
    };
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
        format!("        android:icon=\"@mipmap/{}\"\n", crate::manifest::ANDROID_LAUNCHER_ICON)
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
    if manifest.app.keyboard_mode != nativeview_abi::KeyboardMode::Auto {
        out.push_str(&format!(
            "        <meta-data\n\
             \x20           android:name=\"{}\"\n\
             \x20           android:value=\"{}\" />\n",
            nativeview_abi::keyboard::ANDROID_META_KEYBOARD_MODE,
            manifest.app.keyboard_mode.name(),
        ));
    }
    if let Some(meta_val) = manifest.app.privacy_screen.android_meta_value() {
        out.push_str(&format!(
            "        <meta-data\n\
             \x20           android:name=\"{ANDROID_META_PRIVACY_SCREEN}\"\n\
             \x20           android:value=\"{meta_val}\" />\n"
        ));
    }
    // Both View and Compose host a Rust ReactiveSurface whose state lives in memory, so
    // orientation, size, density, font-scale, and night-mode changes are handled in place via
    // `onConfigurationChanged` instead of destroying and recreating the Activity.
    let config_changes =
        "orientation|screenSize|smallestScreenSize|screenLayout|keyboardHidden|density|fontScale|uiMode";
    let soft_input_mode = manifest.app.keyboard_mode.android_soft_input_mode_attr();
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
         \x20           android:windowSoftInputMode=\"{soft_input_mode}\"\n\
         \x20           android:resizeableActivity=\"{}\"\n\
         \x20           android:supportsPictureInPicture=\"{}\"\n\
         \x20           android:configChanges=\"{config_changes}\"",
        if resizeable { "true" } else { "false" },
        if manifest.app.pip { "true" } else { "false" },
    ));
    let _ = shell;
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
    out.push_str("        </activity>\n");
    if let Some(pkg) = view_pkg {
        out.push_str(&format!(
            "        <provider\n\
             \x20           android:name=\"io.github.nativeview.share.AttachmentProvider\"\n\
             \x20           android:authorities=\"{pkg}.nv.share\"\n\
             \x20           android:exported=\"false\"\n\
             \x20           android:grantUriPermissions=\"true\" />\n"
        ));
    }
    out.push_str(
        "    </application>\n\
         </manifest>\n",
    );
    Ok(out)
}
