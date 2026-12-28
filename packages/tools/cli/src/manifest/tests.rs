use serde_json::Value;

use super::{
    AndroidShell, AppPresenceConfig, EntitlementValue, ManifestAppInfo, ManifestError, NvManifest,
};

fn sample_info() -> ManifestAppInfo {
    ManifestAppInfo::new("nativeview-example-camera-demo", "0.1.0", "nativeview_camera_demo")
}

#[test]
fn parses_defaults_and_full_manifest_schema() {
    let empty = NvManifest::parse_toml("").expect("empty nativeview.toml uses defaults");
    assert_eq!(empty, NvManifest::default());
    assert_eq!(empty.resolved_name(&sample_info()), "nativeview-example-camera-demo");
    assert_eq!(empty.resolved_id(&sample_info()), "io.github.nativeview.nativeview.camera.demo");
    assert_eq!(empty.resolved_executable(&sample_info()), "nativeview_camera_demo");

    let full = NvManifest::parse_toml(
        r#"
[app]
name = "NV Camera Demo"
id = "io.github.nativeview.camera.demo"
presence = "adaptive"
width = 920
height = 860
multi_scene = true
pip = true

[app.shell]
macos = "skia"
linux = "qt"
windows = "windows"
android = "compose"

[apple]
min_macos = "14.0"
min_ios = "17.0"
url_schemes = ["nvcam"]

[apple.usage_descriptions]
NSCameraUsageDescription = "Live preview & capture."
NSMicrophoneUsageDescription = "Audio recording."

[apple.entitlements]
"com.apple.security.device.camera" = true
"com.apple.security.app-sandbox" = false
"com.apple.security.application-groups" = ["group.io.github.nativeview.demo"]

[android]
min_sdk = 26
target_sdk = 35
permissions = ["android.permission.CAMERA", "android.permission.RECORD_AUDIO"]

[web]
root = "web"
index = "index.html"

[web.extension]
name = "Camera Companion"
popup = "popup.html"
service_worker = "background.js"
assets = ["popup.js"]
"#,
    )
    .expect("full manifest parses");

    assert_eq!(full.app.presence, AppPresenceConfig::Adaptive);
    assert_eq!(full.resolved_executable(&sample_info()), "NVCameraDemo");
    assert_eq!(full.app.shell.macos.as_deref(), Some("skia"));
    assert_eq!(full.app.shell.linux.as_deref(), Some("qt"));
    assert_eq!(full.app.shell.windows.as_deref(), Some("windows"));
    assert_eq!(full.app.shell.android, Some(AndroidShell::Compose));
    assert_eq!(
        full.apple.entitlements.get("com.apple.security.application-groups"),
        Some(&EntitlementValue::Array(vec!["group.io.github.nativeview.demo".to_owned()]))
    );
}

#[test]
fn emits_complete_macos_ios_entitlements_android_and_mv3_manifests() {
    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "NV \"Demo\" <A&B>"
id = "io.github.nativeview.demo"
executable = "NvDemo"
presence = "adaptive"
width = 920
height = 860
multi_scene = true
pip = true

[apple]
url_schemes = ["nvdemo"]

[apple.usage_descriptions]
NSCameraUsageDescription = "Camera & video"

[apple.entitlements]
"com.apple.security.device.camera" = true
"com.apple.developer.team-identifier" = "TEAM123"
"com.apple.security.application-groups" = ["group.io.github.nativeview"]

[android]
permissions = ["android.permission.CAMERA"]

[web.extension]
popup = "popup.html"
service_worker = "background.js"
assets = ["popup.js"]
"#,
    )
    .unwrap();
    let info = sample_info();

    let mac_plist = manifest.emit_macos_info_plist(&info, Some("io.github.nativeview.demo.skia"));
    assert!(mac_plist.contains("<string>io.github.nativeview.demo.skia</string>"));
    assert!(mac_plist.contains("<string>NV &quot;Demo&quot; &lt;A&amp;B&gt;</string>"));
    assert!(mac_plist.contains("<key>LSUIElement</key>\n  <true/>"));
    assert!(mac_plist.contains("<key>NSSupportsAutomaticTermination</key>\n  <false/>"));
    assert!(mac_plist.contains("<key>NvPresence</key>\n  <string>adaptive</string>"));
    assert!(mac_plist.contains("<key>NvWindowWidth</key>\n  <integer>920</integer>"));
    assert!(mac_plist.contains("<key>NvWindowHeight</key>\n  <integer>860</integer>"));
    assert!(mac_plist.contains("<key>NSCameraUsageDescription</key>\n  <string>Camera &amp; video</string>"));
    assert!(mac_plist.contains("<string>nvdemo</string>"));

    let ios_plist = manifest.emit_ios_info_plist(&info);
    assert!(ios_plist.contains("<key>UILaunchScreen</key>\n  <dict/>"));
    assert!(ios_plist.contains("<key>UIDeviceFamily</key>"));
    assert!(ios_plist.contains("<key>UIApplicationSupportsIndirectInputEvents</key>\n  <true/>"));
    assert!(ios_plist.contains("<key>UISupportedInterfaceOrientations</key>"));
    assert!(ios_plist.contains("<string>UIInterfaceOrientationPortraitUpsideDown</string>"));
    assert!(ios_plist.contains("<key>UIApplicationSupportsMultipleScenes</key>\n    <true/>"));
    assert!(ios_plist.contains("<key>UISceneDelegateClassName</key>\n          <string>NvIosSceneDelegate</string>"));

    let ent_plist = manifest.emit_apple_entitlements_plist().expect("entitlements");
    assert!(ent_plist.contains("<key>com.apple.security.device.camera</key>\n  <true/>"));
    assert!(ent_plist.contains("<key>com.apple.developer.team-identifier</key>\n  <string>TEAM123</string>"));
    assert!(ent_plist.contains("<string>group.io.github.nativeview</string>"));
    assert!(NvManifest::default().emit_apple_entitlements_plist().is_none());

    let android = manifest.emit_android_manifest_xml(&info).expect("android manifest");
    assert!(android.contains("android.permission.INTERNET"));
    assert!(android.contains("android.permission.CAMERA"));
    assert!(android.contains("android:extractNativeLibs=\"true\""));
    assert!(android.contains("android:enableOnBackInvokedCallback=\"true\""));
    assert!(android.contains("android:windowSoftInputMode=\"adjustNothing|stateHidden\""));
    assert!(android.contains("android:resizeableActivity=\"true\""));
    assert!(android.contains("android:supportsPictureInPicture=\"true\""));
    assert!(android.contains("android:scheme=\"https\""));
    assert!(android.contains("android:name=\".MainActivity\""));
    assert!(!android.contains("package=\""));

    let android_view = manifest.emit_android_manifest_xml_for(&info, AndroidShell::View).expect("android view manifest");
    assert!(android_view.contains("package=\"io.github.nativeview.demo\""));
    assert!(android_view.contains("android:minSdkVersion=\"24\""));
    assert!(android_view.contains("android:targetSdkVersion=\"35\""));
    assert!(android_view.contains("android:name=\"io.github.nativeview.android.NvMainActivity\""));
    assert!(android_view.contains("android.permission.CAMERA"));
    assert!(android_view.contains("android.support.customtabs.action.CustomTabsService"));
    assert!(android_view.contains("android.intent.action.SEND"));
    assert!(android_view.contains("android.intent.action.SEND_MULTIPLE"));
    assert!(android_view.contains("android:name=\"io.github.nativeview.share.AttachmentProvider\""));
    assert!(android_view.contains("android:authorities=\"io.github.nativeview.demo.nv.share\""));
    assert!(android_view.contains("android:exported=\"false\""));
    assert!(android_view.contains("android:grantUriPermissions=\"true\""));
    assert!(!android.contains("io.github.nativeview.share.AttachmentProvider"));

    let mv3 = manifest.emit_web_mv3_manifest_json(&info).expect("mv3 json");
    let parsed: Value = serde_json::from_str(&mv3).expect("valid json");
    assert_eq!(parsed["manifest_version"], 3);
    assert_eq!(parsed["version"], "0.1.0");
    assert_eq!(parsed["action"]["default_popup"], "popup.html");
    assert_eq!(parsed["background"]["service_worker"], "background.js");
    assert_eq!(parsed["background"]["type"], "module");
    assert_eq!(
        parsed["content_security_policy"]["extension_pages"],
        "script-src 'self' 'wasm-unsafe-eval'; object-src 'self'"
    );
}

#[test]
fn rejects_unknown_fields_and_invalid_values() {
    assert!(matches!(
        NvManifest::parse_toml("[app_scene]\npresence = \"adaptive\"\n"),
        Err(ManifestError::TomlParse(_))
    ));
    assert!(matches!(
        NvManifest::parse_toml("[app]\npresence = \"menubar\"\n"),
        Err(ManifestError::InvalidField { field: "app.presence", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[app.shell]\nmacos = \"gtk\"\n"),
        Err(ManifestError::InvalidField { field: "app.shell.macos", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[app.shell]\nandroid = \"flutter\"\n"),
        Err(ManifestError::InvalidField { field: "app.shell.android", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[web.extension]\npopup = \"../evil.html\"\n"),
        Err(ManifestError::InvalidField { field: "web.extension.popup", .. })
    ));
    assert!(matches!(
        NvManifest::default().emit_web_mv3_manifest_json(&sample_info()),
        Err(ManifestError::InvalidField { field: "web.extension", .. })
    ));

    // Single-component executable, reverse-DNS app.id, android SDK bounds, entitlements, and `foo..bar.js`.
    for bad_exe in ["sub/Exe", ".hidden", "My App", ".."] {
        assert!(matches!(
            NvManifest::parse_toml(&format!("[app]\nexecutable = \"{bad_exe}\"\n")),
            Err(ManifestError::InvalidField { field: "app.executable", .. })
        ));
    }
    for bad_id in ["bad id", ".leading", "trailing.", "a..b", "io/github/nativeview"] {
        assert!(matches!(
            NvManifest::parse_toml(&format!("[app]\nid = \"{bad_id}\"\n")),
            Err(ManifestError::InvalidField { field: "app.id", .. })
        ));
    }
    assert!(matches!(
        NvManifest::parse_toml("[android]\nmin_sdk = 36\ntarget_sdk = 35\n"),
        Err(ManifestError::InvalidField { field: "android.min_sdk", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[android]\nmin_sdk = 0\n"),
        Err(ManifestError::InvalidField { field: "android.min_sdk", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[apple.entitlements]\n\"\" = true\n"),
        Err(ManifestError::InvalidField { field: "apple.entitlements", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[apple.entitlements]\n\"com.example.key\" = \"\"\n"),
        Err(ManifestError::InvalidField { field: "apple.entitlements", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[apple.entitlements]\n\"com.example.arr\" = [\"ok\", \"bad\\u0007\"]\n"),
        Err(ManifestError::InvalidField { field: "apple.entitlements", .. })
    ));
    // `foo..bar.js` is a valid filename, and `web.root = "."` is allowed.
    let dot_ok = NvManifest::parse_toml(
        "[web]\nroot = \".\"\nindex = \"app..v2.html\"\n[web.extension]\nassets = [\"foo..bar.js\"]\n",
    )
    .expect("double-dot filenames and web.root='.' must be accepted");
    assert_eq!(dot_ok.web.root, ".");
    assert_eq!(dot_ok.web.index, "app..v2.html");
    assert!(matches!(
        NvManifest::parse_toml("[web]\nindex = \".\"\n"),
        Err(ManifestError::InvalidField { field: "web.index", .. })
    ));

    // Apple OS version validation (`apple.min_ios` and `apple.min_macos`).
    for bad_ver in ["", "17.0/../../bad", "17.0 beta", "17..0", "17.0.1.2", ".17", "17."] {
        assert!(matches!(
            NvManifest::parse_toml(&format!("[apple]\nmin_ios = \"{bad_ver}\"\n")),
            Err(ManifestError::InvalidField { field: "apple.min_ios", .. })
        ));
        assert!(matches!(
            NvManifest::parse_toml(&format!("[apple]\nmin_macos = \"{bad_ver}\"\n")),
            Err(ManifestError::InvalidField { field: "apple.min_macos", .. })
        ));
    }
    let ok_ver = NvManifest::parse_toml("[apple]\nmin_ios = \"17.5.1\"\nmin_macos = \"14.2\"\n")
        .expect("dotted numeric Apple OS versions must be accepted");
    assert_eq!(ok_ver.apple.min_ios, "17.5.1");
    assert_eq!(ok_ver.apple.min_macos, "14.2");

    // iOS Simulator Info.plist adds `nv` pairing URL scheme + default NSLocalNetworkUsageDescription,
    // and iOS entitlements filter macOS App Sandbox-only `com.apple.security.*` keys while keeping app groups.
    let sim_manifest = NvManifest::parse_toml(
        r#"
[apple]
url_schemes = ["myapp"]
[apple.entitlements]
"com.apple.security.device.camera" = true
"com.apple.security.device.audio-input" = true
"com.apple.security.application-groups" = ["group.io.github.nativeview.demo"]
"aps-environment" = "development"
"#,
    )
    .expect("parse sim manifest");
    let sim_plist = sim_manifest.emit_ios_sim_info_plist(&sample_info());
    assert!(sim_plist.contains("<string>myapp</string>"));
    assert!(sim_plist.contains("<string>nv</string>"));
    assert!(sim_plist.contains("<key>NSLocalNetworkUsageDescription</key>"));
    assert!(sim_plist.contains("<key>UIViewControllerBasedStatusBarAppearance</key>"));

    let ios_ent = sim_manifest
        .emit_ios_entitlements_plist()
        .expect("app-groups and aps-environment must remain for iOS");
    assert!(!ios_ent.contains("com.apple.security.device.camera"));
    assert!(!ios_ent.contains("com.apple.security.device.audio-input"));
    assert!(ios_ent.contains("com.apple.security.application-groups"));
    assert!(ios_ent.contains("aps-environment"));

    let mac_only_ent = NvManifest::parse_toml(
        "[apple.entitlements]\n\"com.apple.security.device.camera\" = true\n",
    )
    .unwrap();
    assert!(mac_only_ent.emit_ios_entitlements_plist().is_none());
    assert!(mac_only_ent.emit_apple_entitlements_plist().is_some());

    // Strict Android package ID validation & fallback sanitization.
    let valid_dash = NvManifest::parse_toml("[app]\nid = \"io.github.nativeview.my-app\"\n").unwrap();
    assert_eq!(valid_dash.resolved_android_id(&sample_info()).unwrap(), "io.github.nativeview.my_app");

    for bad_android_id in [
        "singleword",
        "dev.2d.app",
        "dev.-bad.app",
        "io.github.nativeview.class",
        "io.github.nativeview.in",
        "io.github.nativeview.object",
        "io.github.nativeview.fun",
        "io.github.nativeview.val",
        "io.github.nativeview.package",
    ] {
        let m = NvManifest::parse_toml(&format!("[app]\nid = \"{bad_android_id}\"\n")).unwrap();
        assert!(
            m.resolved_android_id(&sample_info()).is_err(),
            "expected invalid Android package id '{bad_android_id}' to be rejected"
        );
    }
    assert!(super::validate_android_package_id("dev._bad.app").is_err());

    let weird_info = ManifestAppInfo::new("2d-in-class", "0.1.0", "2d_in_class");
    let auto_id = NvManifest::default().resolved_android_id(&weird_info).unwrap();
    assert_eq!(auto_id, "io.github.nativeview.a_2d.in_app.class_app");
}

#[test]
fn parses_and_validates_export_section() {
    let info = ManifestAppInfo::new("nativeview-embed-card", "0.2.3", "embed_card");

    // Defaults when [export] is absent.
    let empty = NvManifest::default();
    assert!(empty.export.is_none());
    assert_eq!(empty.resolved_export_spec(), "src/spec.rs");
    assert_eq!(empty.resolved_export_package_name(&info), "nativeview-embed-card");
    assert_eq!(empty.resolved_export_version(&info), "0.2.3");
    assert_eq!(empty.resolved_export_android_package("io.github.nativeview.embed_card"), "io.github.nativeview.embed_card");
    assert_eq!(empty.resolved_export_ios_module_name(Some("EmbedCard"), &info), "NvEmbedCard");
    assert_eq!(empty.resolved_export_ios_module_name(Some("NvDemoCard"), &info), "NvDemoCard");

    // Explicit [export] overrides.
    let parsed = NvManifest::parse_toml(
        r#"
[export]
spec = "src/my_spec.rs"
package_name = "@nativeview/demo-card"
version = "1.4.0-beta.1"
android_package = "io.github.nativeview.demo"
ios_module_name = "NvDemoCard"
"#,
    )
    .expect("valid [export] parses");
    assert_eq!(parsed.resolved_export_spec(), "src/my_spec.rs");
    assert_eq!(parsed.resolved_export_package_name(&info), "@nativeview/demo-card");
    assert_eq!(parsed.resolved_export_version(&info), "1.4.0-beta.1");
    assert_eq!(parsed.resolved_export_android_package("io.github.nativeview.fallback"), "io.github.nativeview.demo");
    assert_eq!(parsed.resolved_export_ios_module_name(Some("Other"), &info), "NvDemoCard");

    // Unknown field rejected (`#[serde(deny_unknown_fields)]`).
    assert!(matches!(
        NvManifest::parse_toml("[export]\nunknown_key = true\n"),
        Err(ManifestError::TomlParse(_))
    ));

    // Invalid export field values rejected.
    assert!(matches!(
        NvManifest::parse_toml("[export]\nspec = \"../escape.rs\"\n"),
        Err(ManifestError::InvalidField { field: "export.spec", .. })
    ));
    for bad_pkg in ["", "UpperCase", "@bad/pkg/extra", "has space", "../pkg"] {
        assert!(matches!(
            NvManifest::parse_toml(&format!("[export]\npackage_name = \"{bad_pkg}\"\n")),
            Err(ManifestError::InvalidField { field: "export.package_name", .. })
        ));
    }
    for bad_ver in ["", "1.0", "v1.0.0", "1.0.0 beta"] {
        assert!(matches!(
            NvManifest::parse_toml(&format!("[export]\nversion = \"{bad_ver}\"\n")),
            Err(ManifestError::InvalidField { field: "export.version", .. })
        ));
    }
    for bad_android in [
        "",
        "io.github.nativeview-bad",
        "123.pkg",
        "dev..nv",
        "com.default.app",
        "dev.in.card",
        "dev.class.widget",
    ] {
        assert!(matches!(
            NvManifest::parse_toml(&format!("[export]\nandroid_package = \"{bad_android}\"\n")),
            Err(ManifestError::InvalidField { field: "export.android_package", .. })
        ));
    }
    for bad_ios in ["", "Nv-Card", "9Bad", "Nv Card"] {
        assert!(matches!(
            NvManifest::parse_toml(&format!("[export]\nios_module_name = \"{bad_ios}\"\n")),
            Err(ManifestError::InvalidField { field: "export.ios_module_name", .. })
        ));
    }
}

#[test]
fn parses_and_validates_apple_team_id() {
    assert_eq!(NvManifest::default().apple.team_id, None);
    let parsed = NvManifest::parse_toml("[apple]\nteam_id = \"a1b2c3d4e5\"\n")
        .expect("valid 10-char team_id parses");
    assert_eq!(parsed.apple.team_id.as_deref(), Some("A1B2C3D4E5"));

    for bad in ["", "SHORT", "TOOLONG12345", "A1B2C-D4E5", "A1B2C3D4E!"] {
        assert!(
            matches!(
                NvManifest::parse_toml(&format!("[apple]\nteam_id = \"{bad}\"\n")),
                Err(ManifestError::InvalidField { field: "apple.team_id", .. })
            ),
            "expected invalid team_id rejection for '{bad}'"
        );
    }
}

#[test]
fn parses_signing_sections_and_data_protection_keychain_entitlements() {
    use super::{
        AndroidArtifactFormat, LinuxSignTool, SigningModeConfig, WindowsSignTool,
    };

    let full = NvManifest::parse_toml(
        r#"
[app]
name = "Signed App"
id = "io.github.nativeview.signed"

[apple]
team_id = "A1B2C3D4E5"

[apple.entitlements]
"com.apple.application-identifier" = "$(AppIdentifierPrefix)io.github.nativeview.signed"
"keychain-access-groups" = ["$(AppIdentifierPrefix)io.github.nativeview.signed"]

[signing]
mode = "release"

[signing.apple]
identity = "Developer ID Application: Example Corp (A1B2C3D4E5)"
identity_env = "CUSTOM_APPLE_ID"
provisioning_profile = "profiles/app.provisionprofile"
hardened_runtime = true
timestamp = true

[signing.apple.notarize]
enabled = true
keychain_profile = "notary-ci"
staple = true

[signing.android]
keystore = "keys/upload.jks"
key_alias = "release"
store_password_env = "ANDROID_STORE_PW"
key_password_env = "ANDROID_KEY_PW"
format = "aab"
v2_signing = true

[signing.windows]
tool = "osslsigncode"
pfx_path = "certs/win.pfx"
pfx_password_env = "WIN_PFX_PW"
timestamp = true
timestamp_url = "https://tsa.example.invalid/rfc3161"
digest_algorithm = "sha384"

[signing.linux]
tool = "gpg"
gpg_key_id = "0123456789ABCDEF"
passphrase_env = "LINUX_GPG_PASS"
armor = false
digest_algorithm = "sha512"
"#,
    )
    .expect("valid [signing] manifest must parse");

    assert_eq!(full.signing.mode, SigningModeConfig::Release);
    assert_eq!(full.signing.apple.identity_env.as_deref(), Some("CUSTOM_APPLE_ID"));
    assert_eq!(full.signing.apple.hardened_runtime, Some(true));
    assert!(full.signing.apple.notarize.as_ref().is_some_and(|n| n.enabled && n.staple));
    assert_eq!(full.signing.android.format, AndroidArtifactFormat::Aab);
    assert_eq!(full.signing.windows.tool, WindowsSignTool::Osslsigncode);
    assert_eq!(full.signing.windows.digest_algorithm, "sha384");
    assert_eq!(full.signing.linux.tool, LinuxSignTool::Gpg);
    assert!(!full.signing.linux.armor);
    assert_eq!(full.signing.linux.digest_algorithm, "SHA512");
    assert!(full.requires_macos_app_bundle());

    // macOS entitlements expand $(AppIdentifierPrefix) -> A1B2C3D4E5.
    let mac_ent = full.emit_apple_entitlements_plist().expect("mac entitlements");
    assert!(mac_ent.contains("<key>com.apple.application-identifier</key>\n  <string>A1B2C3D4E5.io.github.nativeview.signed</string>"));
    assert!(mac_ent.contains("<key>keychain-access-groups</key>\n  <array>\n    <string>A1B2C3D4E5.io.github.nativeview.signed</string>"));

    // iOS entitlements omit macOS-only `com.apple.application-identifier` while retaining `keychain-access-groups`.
    let ios_ent = full.emit_ios_entitlements_plist().expect("ios entitlements");
    assert!(!ios_ent.contains("com.apple.application-identifier"));
    assert!(ios_ent.contains("keychain-access-groups"));
    assert!(ios_ent.contains("A1B2C3D4E5.io.github.nativeview.signed"));

    // Rejects raw secret fields via deny_unknown_fields and invalid *_env names.
    assert!(matches!(
        NvManifest::parse_toml("[signing.android]\nstore_password = \"oops\"\n"),
        Err(ManifestError::TomlParse(_))
    ));
    assert!(matches!(
        NvManifest::parse_toml("[signing.windows]\npfx_password = \"oops\"\n"),
        Err(ManifestError::TomlParse(_))
    ));
    assert!(matches!(
        NvManifest::parse_toml("[signing.android]\nstore_password_env = \"not a var!\"\n"),
        Err(ManifestError::InvalidField { field: "signing.android.store_password_env", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[signing.windows]\ntimestamp_url = \"ftp://bad\"\n"),
        Err(ManifestError::InvalidField { field: "signing.windows.timestamp_url", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[signing.windows]\nthumbprint = \"not-hex\"\n"),
        Err(ManifestError::InvalidField { field: "signing.windows.thumbprint", .. })
    ));
    // Rejects mis-typed keychain-access-groups / com.apple.application-identifier.
    assert!(matches!(
        NvManifest::parse_toml("[apple.entitlements]\n\"keychain-access-groups\" = true\n"),
        Err(ManifestError::InvalidField { field: "apple.entitlements", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[apple.entitlements]\n\"keychain-access-groups\" = []\n"),
        Err(ManifestError::InvalidField { field: "apple.entitlements", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[apple.entitlements]\n\"com.apple.application-identifier\" = [\"bad\"]\n"),
        Err(ManifestError::InvalidField { field: "apple.entitlements", .. })
    ));
}

#[test]
fn parses_apple_dmg_section_and_emits_auto_install_plist_flag_only_when_requested() {
    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Demo App"

[apple.dmg]
volume_name = "Demo Installer"
background = "assets/dmg-bg.png"
auto_install = false
"#,
    )
    .expect("valid [apple.dmg]");
    let dmg = manifest.apple.dmg.as_ref().expect("dmg section");
    assert_eq!(dmg.volume_name.as_deref(), Some("Demo Installer"));
    assert_eq!(dmg.background.as_deref(), Some("assets/dmg-bg.png"));
    assert!(!dmg.auto_install);

    let info = ManifestAppInfo::new("demo-app", "0.1.0", "demo_app");
    let plain = manifest.emit_macos_info_plist(&info, None);
    assert!(!plain.contains(super::APPLE_PLIST_KEY_AUTO_INSTALL_FROM_DMG));
    let with_auto = manifest.emit_macos_info_plist_with_dmg_install(&info, None, true);
    assert!(with_auto.contains("<key>NvAutoInstallFromDMG</key>\n  <true/>"));

    // Rejects parent-traversal background paths.
    assert!(matches!(
        NvManifest::parse_toml("[apple.dmg]\nbackground = \"../escape.png\"\n"),
        Err(ManifestError::InvalidField { field: "apple.dmg.background", .. })
    ));
}

#[test]
fn parses_and_emits_cross_platform_url_schemes_app_links_and_linux_desktop() {
    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Native View Companion"
id = "org.nativeview.companion"
executable = "NativeViewCompanion"
icon = "assets/mark.svg"
url_schemes = ["nv"]

[android]
abis = ["arm64-v8a", "x86_64"]

[[android.app_links]]
scheme = "https"
host = "nativeview.org"
path_prefix = "/docs"
auto_verify = true

[linux]
comment = "Native View Companion shell"
categories = ["Development", "Utility"]
"#,
    )
    .expect("valid cross-platform url_schemes manifest");

    let info = ManifestAppInfo::new("nativeview-companion", "0.1.0", "nv_companion");
    assert_eq!(manifest.apple.url_schemes, vec!["nv"]);
    assert_eq!(manifest.android.url_schemes, vec!["nv"]);
    assert_eq!(manifest.windows.url_schemes, vec!["nv"]);
    assert_eq!(manifest.linux.url_schemes, vec!["nv"]);
    assert_eq!(manifest.android.resolved_abis(), vec!["arm64-v8a", "x86_64"]);

    let android_xml = manifest.emit_android_manifest_xml(&info).expect("android manifest");
    assert!(android_xml.contains("android:launchMode=\"singleTask\""));
    assert!(android_xml.contains("<data android:scheme=\"nv\" />"));
    assert!(android_xml.contains("<intent-filter android:autoVerify=\"true\">"));
    assert!(android_xml.contains("android:host=\"nativeview.org\" android:pathPrefix=\"/docs\""));

    let appx = manifest.emit_windows_appxmanifest(&info, "NativeViewCompanion.exe", super::WindowsArch::X64);
    assert!(appx.contains("<uap:Protocol Name=\"nv\">"));

    let desktop = manifest.emit_linux_desktop_entry(&info, "NativeViewCompanion", "org.nativeview.companion");
    assert!(desktop.contains("MimeType=x-scheme-handler/nv;\n"));
    assert!(desktop.contains("Exec=NativeViewCompanion %u\n"));

    // Categories are escaped through desktop_escape on emission.
    let mut escaped_m = manifest.clone();
    escaped_m.linux.categories = vec!["Dev\\Tool".to_owned(), "Utility".to_owned()];
    let escaped_desktop = escaped_m.emit_linux_desktop_entry(&info, "App%u", "org.nativeview.companion");
    assert!(escaped_desktop.contains("Categories=Dev\\\\Tool;Utility;\n"));
    assert!(escaped_desktop.contains("Exec=App%%u %u\n"));

    // Invalid URL schemes (app & apple), Android ABI, app_links.path_prefix, and shell-metachar executables are rejected.
    assert!(matches!(
        NvManifest::parse_toml("[app]\nurl_schemes = [\"123bad\"]\n"),
        Err(ManifestError::InvalidField { field: "app.url_schemes", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[apple]\nurl_schemes = [\"bad scheme!\"]\n"),
        Err(ManifestError::InvalidField { field: "apple.url_schemes", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[android]\nabis = [\"mips64\"]\n"),
        Err(ManifestError::InvalidField { field: "android.abis", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[[android.app_links]]\nhost = \"nativeview.org\"\npath_prefix = \"docs\"\n"),
        Err(ManifestError::InvalidField { field: "android.app_links.path_prefix", .. })
    ));
    for bad_exe in ["a$b", "a`id`", "a;b", "a&b", "a|b", "a\"b", "a'b", "a(b)", "a%u", "a b"] {
        let toml = format!("[app]\nexecutable = {}\n", toml::Value::String(bad_exe.to_owned()));
        assert!(
            matches!(
                NvManifest::parse_toml(&toml),
                Err(ManifestError::InvalidField { field: "app.executable", .. })
            ),
            "expected app.executable rejection for {bad_exe:?}"
        );
    }
}

#[test]
fn parses_and_emits_apple_app_clip_and_associated_domains() {
    let manifest = NvManifest::parse_toml(
        r#"
[app]
name = "Samuel Scheit"
id = "com.samuelscheit.portfolio"
executable = "SamuelScheit"

[apple]
team_id = "Y4P7CCCTTK"
associated_domains = ["applinks:samuelscheit.com"]

[apple.app_clip]
associated_domains = ["samuelscheit.com", "appclips:samuelscheit.com"]
invocation_url = "https://samuelscheit.com/projects/tenorm/"
no_default_features = true
features = ["native-clip"]
ephemeral_notifications = true
"#,
    )
    .expect("valid app clip manifest");

    let info = ManifestAppInfo::new("portfolio", "0.1.0", "portfolio");
    assert_eq!(manifest.resolved_app_clip_id(&info), "com.samuelscheit.portfolio.Clip");
    assert_eq!(manifest.resolved_app_clip_name(&info), "Samuel Scheit");
    assert_eq!(manifest.resolved_app_clip_executable(&info), "SamuelScheitClip");
    let clip = manifest.apple.app_clip.as_ref().unwrap();
    assert_eq!(clip.associated_domains, vec!["appclips:samuelscheit.com"]);
    assert!(clip.no_default_features);
    assert_eq!(clip.features, vec!["native-clip"]);

    let parent_ent = manifest.emit_ios_entitlements_plist().unwrap();
    assert!(parent_ent.contains("<key>com.apple.developer.associated-domains</key>"));
    assert!(parent_ent.contains("<string>applinks:samuelscheit.com</string>"));

    let clip_plist = manifest.emit_ios_app_clip_info_plist(&info).unwrap();
    assert!(clip_plist.contains("<key>NSAppClip</key>"));
    assert!(clip_plist.contains("<key>NSAppClipRequestEphemeralUserNotification</key>\n    <true/>"));
    assert!(clip_plist.contains("<key>NSAppClipRequestLocationConfirmation</key>\n    <false/>"));
    assert!(clip_plist.contains("<string>com.samuelscheit.portfolio.Clip</string>"));
    assert!(clip_plist.contains("<string>SamuelScheitClip</string>"));
    assert!(clip_plist.contains("<string>NvIosSceneDelegate</string>"));
    assert!(clip_plist.contains("<string>UIInterfaceOrientationPortraitUpsideDown</string>"));

    let clip_ent = manifest
        .emit_ios_app_clip_entitlements_plist_with_team(&info, None)
        .unwrap();
    assert!(clip_ent.contains("<key>com.apple.developer.parent-application-identifiers</key>"));
    assert!(clip_ent.contains("<string>Y4P7CCCTTK.com.samuelscheit.portfolio</string>"));
    assert!(clip_ent.contains("<string>appclips:samuelscheit.com</string>"));

    let clip_xcode_ent = manifest
        .emit_ios_app_clip_entitlements_plist_for_xcode(&info)
        .unwrap();
    assert!(
        clip_xcode_ent.contains("<string>$(AppIdentifierPrefix)com.samuelscheit.portfolio</string>"),
        "Xcode App Clip entitlements must preserve $(AppIdentifierPrefix): {clip_xcode_ent}"
    );
    assert!(clip_xcode_ent.contains("<string>appclips:samuelscheit.com</string>"));

    let aasa = manifest.emit_apple_app_site_association(&info, None).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&aasa).unwrap();
    assert_eq!(
        parsed["appclips"]["apps"][0].as_str(),
        Some("Y4P7CCCTTK.com.samuelscheit.portfolio.Clip")
    );
    assert_eq!(
        parsed["applinks"]["details"][0]["appIDs"][0].as_str(),
        Some("Y4P7CCCTTK.com.samuelscheit.portfolio")
    );

    // Reject an App Clip bundle ID that is not a child of the parent app ID.
    assert!(matches!(
        NvManifest::parse_toml(
            "[app]\nid = \"com.example.app\"\n[apple.app_clip]\nid = \"com.other.Clip\"\n"
        ),
        Err(ManifestError::InvalidField { field: "apple.app_clip.id", .. })
    ));
    // Reject invalid associated domain service.
    assert!(matches!(
        NvManifest::parse_toml("[apple]\nassociated_domains = [\"badsvc:example.com\"]\n"),
        Err(ManifestError::InvalidField { field: "apple.associated_domains", .. })
    ));
}

#[test]
fn parses_and_validates_apple_app_clip_profile_and_modules() {
    let manifest = NvManifest::parse_toml(
        r#"
[app]
id = "com.example.app"

[apple.app_clip]
profile = "clip-opt_1"
modules = ["svg", "image", "video", "button", "text-input", "svg"]
"#,
    )
    .expect("valid app_clip profile & modules");
    let clip = manifest.apple.app_clip.as_ref().unwrap();
    assert_eq!(clip.profile.as_deref(), Some("clip-opt_1"));
    assert_eq!(
        clip.modules.as_deref(),
        Some(&[
            "svg".to_owned(),
            "image".to_owned(),
            "video".to_owned(),
            "button".to_owned(),
            "text-input".to_owned(),
        ][..])
    );

    // Empty modules list is allowed (core host only).
    let minimal = NvManifest::parse_toml("[apple.app_clip]\nmodules = []\n")
        .expect("empty modules list allowed");
    assert_eq!(minimal.apple.app_clip.as_ref().unwrap().modules, Some(Vec::new()));

    // Omitting profile/modules leaves both None.
    let omitted = NvManifest::parse_toml("[apple.app_clip]\n").expect("default app_clip");
    let omitted_clip = omitted.apple.app_clip.as_ref().unwrap();
    assert_eq!(omitted_clip.profile, None);
    assert_eq!(omitted_clip.modules, None);

    // Reject invalid profile names including empty, unsafe chars, "dev", and "test".
    for bad in ["", "   ", "dev", "test", "clip profile", "clip/opt", "clip.opt"] {
        let toml = format!("[apple.app_clip]\nprofile = \"{bad}\"\n");
        assert!(
            matches!(
                NvManifest::parse_toml(&toml),
                Err(ManifestError::InvalidField { field: "apple.app_clip.profile", .. })
            ),
            "expected invalid app_clip.profile for {bad:?}"
        );
    }

    // Reject invalid module names (empty or unsafe characters).
    for bad in ["", "   ", "bad module", "../evil", "mod;rm", "mod.name"] {
        let toml = format!("[apple.app_clip]\nmodules = [\"{bad}\"]\n");
        assert!(
            matches!(
                NvManifest::parse_toml(&toml),
                Err(ManifestError::InvalidField { field: "apple.app_clip.modules", .. })
            ),
            "expected invalid app_clip.modules for {bad:?}"
        );
    }
}

#[test]
fn validates_and_emits_smart_app_banner_and_android_asset_links() {
    let fp_lower = "aa:bb:cc:dd:ee:ff:00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee:ff:00:11:22:33:44:55:66:77:88:99";
    let fp_upper = "AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99";
    let info = ManifestAppInfo::new("portfolio", "0.1.0", "portfolio");

    // Smart App Banner without app_clip
    let banner_only = NvManifest::parse_toml(
        r#"
[app]
id = "com.example.app"

[apple]
app_store_id = "1234567890"
"#,
    )
    .expect("valid app_store_id");
    assert_eq!(banner_only.apple.app_store_id.as_deref(), Some("1234567890"));
    assert_eq!(
        banner_only.emit_apple_smart_app_banner_meta(&info).as_deref(),
        Some("<meta name=\"apple-itunes-app\" content=\"app-id=1234567890\">")
    );

    // Smart App Banner with app_clip
    let with_clip = NvManifest::parse_toml(
        r#"
[app]
id = "com.example.app"

[apple]
app_store_id = "1234567890"

[apple.app_clip]
associated_domains = ["appclips:example.com"]
"#,
    )
    .expect("valid app_store_id with app_clip");
    let meta = with_clip
        .emit_apple_smart_app_banner_meta(&info)
        .expect("banner meta");
    assert_eq!(
        meta,
        "<meta name=\"apple-itunes-app\" content=\"app-id=1234567890, app-clip-bundle-id=com.example.app.Clip, app-clip-display=card\">"
    );

    // No banner when app_store_id is absent
    assert_eq!(NvManifest::default().emit_apple_smart_app_banner_meta(&info), None);

    // Invalid app_store_id values rejected
    for bad in ["", "   ", "abc123", "123-456", "id12345"] {
        let toml = format!("[apple]\napp_store_id = \"{bad}\"\n");
        assert!(
            matches!(
                NvManifest::parse_toml(&toml),
                Err(ManifestError::InvalidField { field: "apple.app_store_id", .. })
            ),
            "expected apple.app_store_id rejection for {bad:?}"
        );
    }

    // HTML injection + idempotency + ignoring commented-out banner
    let html = "<!doctype html><html><head><title>App</title></head><body></body></html>";
    let injected = super::inject_apple_smart_app_banner_html(html, &meta);
    assert!(injected.contains(&format!("{meta}\n</head>")));
    assert_eq!(super::inject_apple_smart_app_banner_html(&injected, &meta), injected);
    let pre_authored = "<html><head><meta name='apple-itunes-app' content='app-id=999'></head><body></body></html>";
    assert_eq!(super::inject_apple_smart_app_banner_html(pre_authored, &meta), pre_authored);
    let commented = "<html><head><!-- <meta name=\"apple-itunes-app\" content=\"app-id=999\"> --></head><body></body></html>";
    let injected_commented = super::inject_apple_smart_app_banner_html(commented, &meta);
    assert!(injected_commented.contains(&format!("{meta}\n</head>")));

    // Android assetlinks.json emission + fingerprint uppercase normalization & deduplication
    let android_manifest = NvManifest::parse_toml(&format!(
        r#"
[app]
id = "com.example.app"

[android]
sha256_cert_fingerprints = ["{fp_lower}", "{fp_upper}"]

[[android.app_links]]
host = "example.com"
"#
    ))
    .expect("valid android assetlinks manifest");
    assert_eq!(android_manifest.android.sha256_cert_fingerprints, vec![fp_upper.to_owned()]);
    let al_raw = android_manifest
        .emit_android_asset_links(&info)
        .expect("assetlinks json");
    let al: serde_json::Value = serde_json::from_str(&al_raw).expect("parse assetlinks");
    assert_eq!(
        al,
        serde_json::json!([{
            "relation": ["delegate_permission/common.handle_all_urls"],
            "target": {
                "namespace": "android_app",
                "package_name": "com.example.app",
                "sha256_cert_fingerprints": [fp_upper],
            }
        }])
    );

    // Omitted when either app_links or sha256_cert_fingerprints is empty
    let no_links = NvManifest::parse_toml(&format!(
        "[android]\nsha256_cert_fingerprints = [\"{fp_upper}\"]\n"
    ))
    .expect("valid fingerprints without app_links");
    assert_eq!(no_links.emit_android_asset_links(&info), None);
    let no_fps = NvManifest::parse_toml("[[android.app_links]]\nhost = \"example.com\"\n")
        .expect("valid app_links without fingerprints");
    assert_eq!(no_fps.emit_android_asset_links(&info), None);

    // Invalid SHA-256 certificate fingerprints rejected
    for bad in [
        "",
        "AA:BB:CC",
        "ZZ:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99",
        "AABBCCDDEEFF00112233445566778899AABBCCDDEEFF00112233445566778899",
        "A:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99:AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99",
    ] {
        let toml = format!("[android]\nsha256_cert_fingerprints = [\"{bad}\"]\n");
        assert!(
            matches!(
                NvManifest::parse_toml(&toml),
                Err(ManifestError::InvalidField { field: "android.sha256_cert_fingerprints", .. })
            ),
            "expected android.sha256_cert_fingerprints rejection for {bad:?}"
        );
    }
}

#[test]
fn parses_and_validates_build_section_wire_link_and_size_profile() {
    use super::{BuildSection, LinkMode, SizeProfileMode, WireMode};

    let def = NvManifest::parse_toml("").expect("default manifest");
    assert_eq!(
        def.build,
        BuildSection {
            wire: WireMode::Auto,
            link: LinkMode::Auto,
            size_profile: SizeProfileMode::Auto,
        }
    );

    let m1 = NvManifest::parse_toml(
        "[build]\nwire = false\nlink = \"static\"\nsize_profile = \"min-size\"\n",
    )
    .expect("valid [build] with bool wire=false");
    assert_eq!(m1.build.wire, WireMode::Disabled);
    assert_eq!(m1.build.link, LinkMode::Static);
    assert_eq!(m1.build.size_profile, SizeProfileMode::MinSize);

    let m2 = NvManifest::parse_toml(
        "[build]\nwire = true\nlink = \"dynamic\"\nsize_profile = \"release\"\n",
    )
    .expect("valid [build] with bool wire=true");
    assert_eq!(m2.build.wire, WireMode::Enabled);
    assert_eq!(m2.build.link, LinkMode::Dynamic);
    assert_eq!(m2.build.size_profile, SizeProfileMode::Release);

    let m3 = NvManifest::parse_toml("[build]\nwire = \"auto\"\n").expect("wire = auto");
    assert_eq!(m3.build.wire, WireMode::Auto);
    assert!(WireMode::Auto.resolve(false, false));
    assert!(WireMode::Auto.resolve(true, true));
    assert!(!WireMode::Auto.resolve(true, false));
    assert!(WireMode::Enabled.resolve(true, false));
    assert!(!WireMode::Disabled.resolve(false, true));
    assert_eq!(WireMode::parse_cli("auto").unwrap(), WireMode::Auto);
    assert_eq!(WireMode::parse_cli("ON").unwrap(), WireMode::Enabled);
    assert_eq!(WireMode::parse_cli("off").unwrap(), WireMode::Disabled);
    assert!(WireMode::parse_cli("maybe").is_err());

    assert!(!SizeProfileMode::Auto.resolve_size_opt(false, false, true));
    assert!(!SizeProfileMode::Auto.resolve_size_opt(false, true, true));
    assert!(SizeProfileMode::Auto.resolve_size_opt(true, false, true));
    assert!(!SizeProfileMode::Auto.resolve_size_opt(true, false, false));
    assert!(SizeProfileMode::Auto.resolve_size_opt(true, true, false));
    assert!(!SizeProfileMode::Release.resolve_size_opt(true, false, true));
    assert!(SizeProfileMode::Release.resolve_size_opt(true, true, false));
    assert!(SizeProfileMode::MinSize.resolve_size_opt(true, false, false));

    assert!(matches!(
        NvManifest::parse_toml("[build]\nunknown = true\n"),
        Err(ManifestError::TomlParse(_))
    ));
    assert!(matches!(
        NvManifest::parse_toml("[build]\nwire = \"yes\"\n"),
        Err(ManifestError::InvalidField { field: "build.wire", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[build]\nwire = 42\n"),
        Err(ManifestError::TomlParse(_))
    ));
    assert!(matches!(
        NvManifest::parse_toml("[build]\nlink = \"bundle\"\n"),
        Err(ManifestError::InvalidField { field: "build.link", .. })
    ));
    assert!(matches!(
        NvManifest::parse_toml("[build]\nsize_profile = \"tiny\"\n"),
        Err(ManifestError::InvalidField { field: "build.size_profile", .. })
    ));
}
