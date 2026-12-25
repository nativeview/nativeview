//! `[permissions]` lowering into every platform manifest, escape-hatch overrides, and errors.
//! Every emitted document is parsed as XML, so the checks also prove it is well-formed.

use std::collections::BTreeMap;

use super::CAPABILITIES;
use super::super::{
    ManifestAppInfo, ManifestError, ModulePermission, NvManifest, PermissionPlatforms as P,
    WindowsArch, WindowsCapability,
};

const ANDROID_NS: &str = "http://schemas.android.com/apk/res/android";

fn info() -> ManifestAppInfo {
    ManifestAppInfo::new("snap-app", "1.4.2-beta.1", "snap_app")
}

fn appx(m: &NvManifest, executable: &str) -> String {
    m.emit_windows_appxmanifest(&info(), executable, WindowsArch::X64)
}

fn parse(src: &str) -> NvManifest {
    NvManifest::parse_toml(src).unwrap_or_else(|e| panic!("valid manifest: {e}\n{src}"))
}

fn parse_err(src: &str) -> String {
    match NvManifest::parse_toml(src) {
        Err(ManifestError::InvalidField { field, reason }) => format!("{field}: {reason}"),
        Err(other) => other.to_string(),
        Ok(_) => panic!("manifest should be rejected:\n{src}"),
    }
}

/// Top-level `<dict>` of a plist as key -> rendered value (`"true"`, `"false"`, or the string).
fn plist(xml: &str) -> BTreeMap<String, String> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..roxmltree::ParsingOptions::default() };
    let doc = roxmltree::Document::parse_with_options(xml, opts).expect("well-formed plist");
    let dict = doc.root_element().children().find(|n| n.has_tag_name("dict")).expect("dict");
    let nodes: Vec<_> = dict.children().filter(roxmltree::Node::is_element).collect();
    nodes
        .chunks(2)
        .map(|pair| {
            let value = match pair[1].tag_name().name() {
                "true" | "false" => pair[1].tag_name().name().to_owned(),
                _ => pair[1].text().unwrap_or_default().to_owned(),
            };
            (pair[0].text().unwrap_or_default().to_owned(), value)
        })
        .collect()
}

/// `(<uses-permission> name -> maxSdkVersion, <uses-feature> name -> required)`.
fn android(manifest: &NvManifest) -> (BTreeMap<String, Option<String>>, BTreeMap<String, String>) {
    let xml = manifest.emit_android_manifest_xml(&info()).expect("valid AndroidManifest.xml");
    let doc = roxmltree::Document::parse(&xml).expect("well-formed AndroidManifest.xml");
    let attr = |n: &roxmltree::Node, a: &str| n.attribute((ANDROID_NS, a)).map(str::to_owned);
    let mut perms = BTreeMap::new();
    let mut features = BTreeMap::new();
    for n in doc.root_element().children() {
        if n.has_tag_name("uses-permission") {
            let name = attr(&n, "name").expect("name");
            assert!(perms.insert(name, attr(&n, "maxSdkVersion")).is_none(), "duplicate permission");
        } else if n.has_tag_name("uses-feature") {
            features.insert(attr(&n, "name").expect("name"), attr(&n, "required").expect("required"));
        }
    }
    (perms, features)
}

/// `<Capabilities>` children in document order as `"<element> <Name>"`.
fn windows_capabilities(xml: &str) -> Vec<String> {
    let doc = roxmltree::Document::parse(xml).expect("well-formed AppxManifest.xml");
    let caps = doc.descendants().find(|n| n.has_tag_name("Capabilities")).expect("Capabilities");
    caps.children()
        .filter(roxmltree::Node::is_element)
        .map(|n| {
            let prefix = match n.tag_name().namespace() {
                Some(ns) if ns.ends_with("/uap/windows10") => "uap:",
                Some(ns) if ns.ends_with("/restrictedcapabilities") => "rescap:",
                _ => "",
            };
            format!("{prefix}{} {}", n.tag_name().name(), n.attribute("Name").unwrap_or_default())
        })
        .collect()
}

const CAMERA_APP: &str = r#"
[app]
name = "Snap"
id = "com.example.snap"

[permissions]
camera = "Scan receipts"
microphone = { reason = "Record voice notes", required = true }
photos = true
notifications = true
haptics = false
"#;

#[test]
fn unified_permissions_lower_into_apple_info_plists() {
    let m = parse(CAMERA_APP);
    for xml in [m.emit_macos_info_plist(&info(), None), m.emit_ios_info_plist(&info())] {
        let keys = plist(&xml);
        assert_eq!(keys["NSCameraUsageDescription"], "Scan receipts");
        assert_eq!(keys["NSMicrophoneUsageDescription"], "Record voice notes");
        assert_eq!(keys["NSPhotoLibraryUsageDescription"], "Used to choose photos and videos from your library.");
        assert!(!keys.contains_key("NSPhotoLibraryAddUsageDescription"));
    }
    assert!(m.requires_macos_app_bundle(), "usage descriptions need a bundle on macOS");
}

#[test]
fn unified_permissions_lower_into_apple_entitlements() {
    let m = parse(CAMERA_APP);
    let macos = plist(&m.emit_apple_entitlements_plist().expect("macOS entitlements"));
    assert_eq!(
        macos.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "com.apple.security.device.audio-input",
            "com.apple.security.device.camera",
            "com.apple.security.personal-information.photos-library",
        ]
    );
    assert!(macos.values().all(|v| v == "true"));
    // App Sandbox entitlements are macOS-only; iOS reads the Info.plist keys alone.
    assert_eq!(m.emit_ios_entitlements_plist(), None);
}

#[test]
fn unified_permissions_lower_into_android_manifest() {
    let (perms, features) = android(&parse(CAMERA_APP));
    let some = |v: &str| Some(v.to_owned());
    assert_eq!(
        perms,
        BTreeMap::from([
            ("android.permission.CAMERA".to_owned(), None),
            ("android.permission.INTERNET".to_owned(), None),
            ("android.permission.POST_NOTIFICATIONS".to_owned(), None),
            ("android.permission.READ_EXTERNAL_STORAGE".to_owned(), some("32")),
            ("android.permission.READ_MEDIA_IMAGES".to_owned(), None),
            ("android.permission.READ_MEDIA_VIDEO".to_owned(), None),
            ("android.permission.RECORD_AUDIO".to_owned(), None),
        ])
    );
    assert_eq!(
        features,
        BTreeMap::from([
            ("android.hardware.camera".to_owned(), "false".to_owned()),
            ("android.hardware.microphone".to_owned(), "true".to_owned()),
        ])
    );
}

#[test]
fn unified_permissions_lower_into_windows_appxmanifest() {
    let m = parse(CAMERA_APP);
    let xml = appx(&m, "nativeview-windows-shell.exe");
    // Schema order: general, uap, restricted, then device capabilities.
    assert_eq!(
        windows_capabilities(&xml),
        [
            "uap:Capability picturesLibrary",
            "uap:Capability videosLibrary",
            "rescap:Capability runFullTrust",
            "DeviceCapability microphone",
            "DeviceCapability webcam",
        ]
    );
    let doc = roxmltree::Document::parse(&xml).expect("well-formed");
    let identity = doc.descendants().find(|n| n.has_tag_name("Identity")).expect("Identity");
    assert_eq!(identity.attribute("Name"), Some("com.example.snap"));
    assert_eq!(identity.attribute("Publisher"), Some("CN=Snap"));
    assert_eq!(identity.attribute("Version"), Some("1.4.2.0"));
    assert_eq!(identity.attribute("ProcessorArchitecture"), Some("x64"));
    let arm = m.emit_windows_appxmanifest(&info(), "Shell.EXE", WindowsArch::Arm64);
    assert!(arm.contains("ProcessorArchitecture=\"arm64\""), "{arm}");
    assert!(arm.contains("Application Id=\"Shell\""), "{arm}");
    let app = doc.descendants().find(|n| n.has_tag_name("Application")).expect("Application");
    assert_eq!(app.attribute("Executable"), Some("nativeview-windows-shell.exe"));
    assert_eq!(app.attribute("Id"), Some("NativeviewWindowsShell"));
    assert_eq!(app.attribute("EntryPoint"), Some("Windows.FullTrustApplication"));
    let family = doc.descendants().find(|n| n.has_tag_name("TargetDeviceFamily")).expect("family");
    assert_eq!(family.attribute("MinVersion"), Some(super::super::DEFAULT_WINDOWS_MIN_VERSION));
    for (logo, _) in super::super::WINDOWS_LOGOS {
        assert!(xml.contains(logo), "manifest references {logo}");
    }
}

#[test]
fn platform_sections_override_unified_permissions() {
    let m = parse(
        r#"
[app]
name = "Snap"

[permissions]
camera = "Scan receipts"
photos = true
network = true

[apple.usage_descriptions]
NSCameraUsageDescription = "Apple-specific wording"
NSSpeechRecognitionUsageDescription = "Dictate notes"

[apple.entitlements]
"com.apple.security.network.client" = false

[android]
permissions = ["android.permission.READ_EXTERNAL_STORAGE", "android.permission.NFC"]

[windows]
publisher = "CN=Example Corp, O=Example Corp, C=US"
publisher_display_name = "Example"
min_version = "10.0.19041.0"

[windows.capabilities]
internetClient = false
"rescap:broadFileSystemAccess" = true
"device:usb" = true
"#,
    );
    let keys = plist(&m.emit_macos_info_plist(&info(), None));
    assert_eq!(keys["NSCameraUsageDescription"], "Apple-specific wording");
    assert_eq!(keys["NSSpeechRecognitionUsageDescription"], "Dictate notes");
    let ents = plist(&m.emit_apple_entitlements_plist().expect("entitlements"));
    assert!(!ents.contains_key("com.apple.security.network.client"), "{ents:?}");
    assert_eq!(ents["com.apple.security.device.camera"], "true");

    let (perms, _) = android(&m);
    // The explicit entry drops the maxSdkVersion the photos lowering set.
    assert_eq!(perms["android.permission.READ_EXTERNAL_STORAGE"], None);
    assert!(perms.contains_key("android.permission.NFC"));
    assert!(perms.contains_key("android.permission.ACCESS_NETWORK_STATE"));

    let xml = appx(&m, "shell.exe");
    let caps = windows_capabilities(&xml);
    assert!(!caps.iter().any(|c| c.contains("internetClient")), "{caps:?}");
    assert!(caps.contains(&"rescap:Capability broadFileSystemAccess".to_owned()));
    assert!(caps.contains(&"DeviceCapability usb".to_owned()));
    assert!(caps.contains(&"DeviceCapability webcam".to_owned()));
    assert!(xml.contains("Publisher=\"CN=Example Corp, O=Example Corp, C=US\""));
    assert!(xml.contains("<PublisherDisplayName>Example</PublisherDisplayName>"));
    assert!(xml.contains("MinVersion=\"10.0.19041.0\""));
}

#[test]
fn false_entitlement_removes_lowered_and_explicit_keys() {
    // Removing the only lowered entitlement leaves no entitlements file at all.
    let m = parse(
        "[permissions]\nnetwork = true\n\n[apple.entitlements]\n\"com.apple.security.network.client\" = false\n",
    );
    assert!(m.apple.entitlements.is_empty(), "{:?}", m.apple.entitlements);
    assert_eq!(m.emit_apple_entitlements_plist(), None);
    assert_eq!(m.emit_ios_entitlements_plist(), None);
    // The other platforms keep what `network` lowered.
    assert!(android(&m).0.contains_key("android.permission.ACCESS_NETWORK_STATE"));

    // `local_network` lowers client + server; removing one keeps the other.
    let m = parse(
        "[permissions]\nlocal_network = \"Find devices\"\n\n[apple.entitlements]\n\"com.apple.security.network.server\" = false\n\"com.apple.security.cs.allow-jit\" = false\n",
    );
    let ents = plist(&m.emit_apple_entitlements_plist().expect("entitlements"));
    assert_eq!(ents.keys().collect::<Vec<_>>(), ["com.apple.security.network.client"]);

    // `false` on a key nothing added, and on keys with stricter value rules, is a no-op removal.
    let m = parse(
        "[apple.entitlements]\n\"keychain-access-groups\" = false\n\"com.apple.application-identifier\" = false\n\"com.apple.security.app-sandbox\" = false\n",
    );
    assert_eq!(m, parse(""));
}

#[test]
fn location_reason_wins_over_location_always_for_when_in_use() {
    let m = parse(
        "[permissions]\nlocation = \"Show nearby stores\"\nlocation_always = \"Track your runs\"\n",
    );
    let keys = plist(&m.emit_ios_info_plist(&info()));
    assert_eq!(keys["NSLocationWhenInUseUsageDescription"], "Show nearby stores");
    assert_eq!(keys["NSLocationAlwaysAndWhenInUseUsageDescription"], "Track your runs");
    let (perms, features) = android(&m);
    assert!(perms.contains_key("android.permission.ACCESS_BACKGROUND_LOCATION"));
    assert_eq!(features["android.hardware.location.gps"], "false");

    let only_always = parse("[permissions]\nlocation_always = \"Track your runs\"\n");
    let keys = plist(&only_always.emit_ios_info_plist(&info()));
    assert_eq!(keys["NSLocationWhenInUseUsageDescription"], "Track your runs");
}

#[test]
fn shared_permissions_keep_the_wider_api_range() {
    // photos (maxSdk 32) and an unrestricted grant of the same permission must not narrow it.
    let m = parse("[permissions]\nphotos = true\nphotos_add = true\n");
    let (perms, _) = android(&m);
    assert_eq!(perms["android.permission.READ_EXTERNAL_STORAGE"], Some("32".to_owned()));
    assert_eq!(perms["android.permission.WRITE_EXTERNAL_STORAGE"], Some("28".to_owned()));
    let caps = windows_capabilities(&appx(&m, "a.exe"));
    assert_eq!(caps.iter().filter(|c| c.ends_with("picturesLibrary")).count(), 1);
}

#[test]
fn empty_permissions_change_nothing() {
    let m = parse("");
    assert_eq!(m.emit_apple_entitlements_plist(), None);
    let (perms, features) = android(&m);
    assert_eq!(perms.keys().collect::<Vec<_>>(), ["android.permission.INTERNET"]);
    assert!(features.is_empty());
    assert_eq!(
        windows_capabilities(&appx(&m, "a.exe")),
        ["rescap:Capability runFullTrust"]
    );
    assert_eq!(parse("[permissions]\ncamera = false\n"), m);
    // An absent `nativeview.toml` reads as empty source, which must equal the defaults.
    assert_eq!(m, NvManifest::default());
}

fn modules(entries: &[(&str, P)]) -> Vec<ModulePermission> {
    entries.iter().map(|(k, p)| ModulePermission { key: (*k).to_owned(), platforms: *p }).collect()
}

fn with_modules(src: &str, entries: &[(&str, P)]) -> Result<NvManifest, ManifestError> {
    NvManifest::parse_toml_with_module_permissions(src, &modules(entries))
}

const CAMERA_MODULE: &[(&str, P)] = &[("camera", P::ALL), ("microphone", P::ALL)];
const MEDIA_PICKER_MODULE: &[(&str, P)] = &[("camera", P::APPLE), ("microphone", P::APPLE)];

#[test]
fn module_permissions_lower_like_true_on_every_platform() {
    let m = with_modules("", CAMERA_MODULE).expect("module permissions");
    assert_eq!(m, parse("[permissions]\ncamera = true\nmicrophone = true\n"));
    for xml in [m.emit_macos_info_plist(&info(), None), m.emit_ios_info_plist(&info())] {
        let keys = plist(&xml);
        assert_eq!(keys["NSCameraUsageDescription"], "Used to take photos and record video.");
        assert_eq!(keys["NSMicrophoneUsageDescription"], "Used to record audio.");
    }
    assert!(m.requires_macos_app_bundle(), "TCC keys only take effect inside a bundle");
    let ent = plist(&m.emit_apple_entitlements_plist().expect("entitlements"));
    assert!(ent.contains_key("com.apple.security.device.camera"));
    assert!(ent.contains_key("com.apple.security.device.audio-input"));
    let (perms, features) = android(&m);
    assert!(perms.contains_key("android.permission.CAMERA"));
    assert!(perms.contains_key("android.permission.RECORD_AUDIO"));
    assert_eq!(features["android.hardware.camera"], "false");
    let caps = windows_capabilities(&appx(&m, "a.exe"));
    assert!(caps.contains(&"DeviceCapability webcam".to_owned()), "{caps:?}");
    assert!(caps.contains(&"DeviceCapability microphone".to_owned()), "{caps:?}");
    // Two modules declaring one key lower once.
    let twice = [CAMERA_MODULE, CAMERA_MODULE].concat();
    assert_eq!(with_modules("", &twice).unwrap(), m);
}

#[test]
fn platform_scoped_module_permissions_lower_only_on_those_platforms() {
    let m = with_modules("", MEDIA_PICKER_MODULE).unwrap();
    let keys = plist(&m.emit_ios_info_plist(&info()));
    assert_eq!(keys["NSCameraUsageDescription"], "Used to take photos and record video.");
    assert!(keys.contains_key("NSMicrophoneUsageDescription"));
    assert!(plist(&m.emit_apple_entitlements_plist().unwrap()).contains_key("com.apple.security.device.camera"));
    // Declaring CAMERA on Android would make `ACTION_IMAGE_CAPTURE` throw until granted.
    let (perms, features) = android(&m);
    assert_eq!(perms.keys().collect::<Vec<_>>(), ["android.permission.INTERNET"]);
    assert!(features.is_empty());
    assert_eq!(windows_capabilities(&appx(&m, "a.exe")), ["rescap:Capability runFullTrust"]);

    let android_only = with_modules("", &[("camera", P::ANDROID)]).unwrap();
    assert!(android_only.apple.usage_descriptions.is_empty());
    assert!(android(&android_only).0.contains_key("android.permission.CAMERA"));
    let windows_only = with_modules("", &[("camera", P::WINDOWS)]).unwrap();
    assert_eq!(windows_capabilities(&appx(&windows_only, "a.exe")).len(), 2);
    assert!(android(&windows_only).1.is_empty());

    // Modules declaring one key on different platforms combine to the union.
    let both = [MEDIA_PICKER_MODULE, CAMERA_MODULE].concat();
    assert_eq!(with_modules("", &both).unwrap(), with_modules("", CAMERA_MODULE).unwrap());
    let union = with_modules("", &[("camera", P::APPLE), ("camera", P::ANDROID)]).unwrap();
    assert_eq!(union, with_modules("", &[("camera", P::APPLE.union(P::ANDROID))]).unwrap());
    assert!(windows_capabilities(&appx(&union, "a.exe")).len() == 1);

    // The app's own entry applies on every platform, whatever scope the module declared.
    let app = with_modules("[permissions]\ncamera = \"Scan receipts\"\n", MEDIA_PICKER_MODULE).unwrap();
    assert!(android(&app).0.contains_key("android.permission.CAMERA"));
    assert_eq!(app.apple.usage_descriptions["NSCameraUsageDescription"], "Scan receipts");
}

#[test]
fn permission_platform_names_parse_strictly() {
    assert_eq!(P::parse(["apple", "android", "windows"]), Ok(P::ALL));
    assert_eq!(P::parse(["apple", "apple"]), Ok(P::APPLE));
    assert!(P::ALL.contains(P::WINDOWS) && !P::APPLE.contains(P::ANDROID));
    let ios = P::parse(["ios"]).unwrap_err();
    assert!(ios.contains("unknown platform 'ios'") && ios.contains("apple"), "{ios}");
    assert!(P::parse([]).unwrap_err().contains("at least one platform"));
}

#[test]
fn app_permissions_override_and_opt_out_of_module_permissions() {
    let src = "[permissions]\ncamera = \"Scan receipts\"\nmicrophone = false\n";
    let m = with_modules(src, CAMERA_MODULE).unwrap();
    assert_eq!(m, parse(src), "the app's own entries win over module defaults");
    let keys = plist(&m.emit_macos_info_plist(&info(), None));
    assert_eq!(keys["NSCameraUsageDescription"], "Scan receipts");
    assert!(!keys.contains_key("NSMicrophoneUsageDescription"));
    assert!(!android(&m).0.contains_key("android.permission.RECORD_AUDIO"));

    let detailed = with_modules("[permissions]\ncamera = { required = true }\n", CAMERA_MODULE).unwrap();
    assert_eq!(android(&detailed).1["android.hardware.camera"], "true");

    // Platform escape hatches still apply after module lowering.
    let hatch = "[apple.usage_descriptions]\nNSCameraUsageDescription = \"Custom\"\n\n[apple.entitlements]\n\"com.apple.security.device.camera\" = false\n";
    let m = with_modules(hatch, CAMERA_MODULE).unwrap();
    assert_eq!(plist(&m.emit_macos_info_plist(&info(), None))["NSCameraUsageDescription"], "Custom");
    let ent = plist(&m.emit_apple_entitlements_plist().expect("entitlements"));
    assert!(!ent.contains_key("com.apple.security.device.camera"));
    assert!(ent.contains_key("com.apple.security.device.audio-input"));
}

#[test]
fn unknown_module_permission_names_the_metadata_field() {
    let err = match with_modules("", &[("webcam", P::ALL)]) {
        Err(ManifestError::InvalidField { field, reason }) => format!("{field}: {reason}"),
        other => panic!("expected InvalidField, got {other:?}"),
    };
    assert!(err.starts_with("package.metadata.nativeview.permissions:"), "{err}");
    assert!(err.contains("'webcam'") && err.contains("camera"), "{err}");
}

#[test]
fn load_for_app_applies_module_permissions_without_a_manifest_file() {
    let dir = std::env::temp_dir().join(format!("nv-module-perms-{}", std::process::id()));
    let cdylib = dir.join("cdylib");
    std::fs::create_dir_all(&cdylib).unwrap();
    let keys = modules(&[("camera", P::ALL)]);
    let bare = NvManifest::load_for_app(&cdylib, &keys).unwrap();
    assert!(bare.apple.usage_descriptions.contains_key("NSCameraUsageDescription"));
    assert_eq!(NvManifest::load_for_dir(&cdylib).unwrap(), NvManifest::default());
    // A leaf `cdylib/` inherits the parent app manifest, whose entries still win.
    std::fs::write(dir.join("nativeview.toml"), "[permissions]\ncamera = false\n").unwrap();
    let opted_out = NvManifest::load_for_app(&cdylib, &keys).unwrap();
    assert!(opted_out.apple.usage_descriptions.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn invalid_permissions_are_rejected_with_guidance() {
    let unknown = parse_err("[permissions]\nwebcam = true\n");
    assert!(unknown.contains("unknown permission 'webcam'") && unknown.contains("camera"), "{unknown}");
    assert!(parse_err("[permissions]\ncamera = \"  \"\n").starts_with("permissions:"));
    let required = parse_err("[permissions]\nnotifications = { required = true }\n");
    assert!(required.contains("has no effect"), "{required}");
    let field = parse_err("[permissions]\ncamera = { reason = \"x\", optional = true }\n");
    assert!(field.contains("camera") || field.contains("permissions"), "{field}");
    assert!(NvManifest::parse_toml("[permissions]\ncamera = 3\n").is_err());
}

#[test]
fn invalid_windows_section_is_rejected_with_guidance() {
    let bare = parse_err("[windows.capabilities]\nspatialPerception = true\n");
    assert!(bare.contains("'uap:spatialPerception'"), "{bare}");
    assert!(parse_err("[windows.capabilities]\n\"foo:bar\" = true\n").contains("unknown prefix"));
    assert!(parse_err("[windows.capabilities]\n\"device:we bcam\" = true\n").contains("ASCII"));
    assert!(parse_err("[windows]\npublisher = \"Example Corp\"\n").contains("CN="));
    assert!(parse_err("[windows]\nmin_version = \"10.0\"\n").contains("four numbers"));
    assert!(parse_err("[windows]\nmax_version_tested = \"10.0.99999.0\"\n").contains("four numbers"));
}

#[test]
fn capability_registry_is_consistent() {
    let mut keys: Vec<&str> = CAPABILITIES.iter().map(|c| c.key).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), CAPABILITIES.len(), "duplicate [permissions] key");
    for c in CAPABILITIES {
        assert!(
            c.apple_usage.is_empty() || !c.default_reason.is_empty(),
            "'{}' shows an OS prompt and needs a default reason",
            c.key
        );
        assert!(
            !(c.apple_usage.is_empty() && c.apple_entitlements.is_empty() && c.android.is_empty() && c.windows.is_empty()),
            "'{}' lowers to nothing",
            c.key
        );
        for spec in c.windows {
            WindowsCapability::parse(spec).unwrap_or_else(|e| panic!("'{}': {e}", c.key));
        }
        // Every capability must parse as `true` and emit well-formed documents.
        let m = parse(&format!("[permissions]\n{} = true\n", c.key));
        plist(&m.emit_macos_info_plist(&info(), None));
        android(&m);
        windows_capabilities(&appx(&m, "a.exe"));
    }
}

#[test]
fn windows_publisher_needs_a_non_blank_common_name() {
    for bad in ["CN=", "CN=  ", "CN=, O=Contoso", "CN= ,O=Contoso", "O=Contoso, CN=Contoso", "cn=Contoso"] {
        let err = parse_err(&format!("[windows]\npublisher = \"{bad}\"\n"));
        assert!(err.starts_with("windows.publisher:") && err.contains("non-empty 'CN='"), "{bad}: {err}");
    }
    let ok = parse("[windows]\npublisher = \"CN=Contoso Ltd, O=Contoso Ltd, C=US\"\n");
    assert_eq!(ok.windows.publisher.as_deref(), Some("CN=Contoso Ltd, O=Contoso Ltd, C=US"));
    // A name made only of DN separators falls back to a valid default publisher.
    let m = parse("[app]\nname = \",=+\"\n");
    assert!(appx(&m, "a.exe").contains("Publisher=\"CN=NativeView\""));
}

#[test]
fn windows_identity_name_overrides_default_id() {
    let m = parse("[app]\nid = \"org.nativeview.companion\"\n[windows]\nidentity_name = \"SamuelScheit.NativeViewCompanion\"\n");
    assert_eq!(m.windows.identity_name.as_deref(), Some("SamuelScheit.NativeViewCompanion"));
    let xml = appx(&m, "app.exe");
    let doc = roxmltree::Document::parse(&xml).expect("manifest parses");
    let identity = doc.descendants().find(|n| n.has_tag_name("Identity")).expect("Identity");
    assert_eq!(identity.attribute("Name"), Some("SamuelScheit.NativeViewCompanion"));
    let err = parse_err("[windows]\nidentity_name = \"   \"\n");
    assert!(err.starts_with("windows.identity_name:"), "{err}");
}

#[test]
fn windows_versions_are_strict_and_ordered() {
    for bad in ["+10.0.17763.0", "10.0.+17763.0", "10.0.17763", "10.0.17763.0.0", "10.0.70000.0", "10.0. 1.0"] {
        let err = parse_err(&format!("[windows]\nmin_version = \"{bad}\"\n"));
        assert!(err.starts_with("windows.min_version:"), "{bad}: {err}");
        let err = parse_err(&format!("[windows]\nmax_version_tested = \"{bad}\"\n"));
        assert!(err.starts_with("windows.max_version_tested:"), "{bad}: {err}");
    }
    // Compared numerically, not as strings ("10.0.9.0" < "10.0.10.0").
    let m = parse("[windows]\nmin_version = \"10.0.9.0\"\nmax_version_tested = \"10.0.10.0\"\n");
    assert_eq!(m.windows.min_version, "10.0.9.0");
    let err = parse_err("[windows]\nmin_version = \"10.0.10.0\"\nmax_version_tested = \"10.0.9.0\"\n");
    assert!(err.contains("newer than max_version_tested"), "{err}");
    // An explicit min_version above the default max_version_tested must raise it too.
    let err = parse_err("[windows]\nmin_version = \"10.0.26200.0\"\n");
    assert!(err.contains("raise max_version_tested"), "{err}");
    parse("[windows]\nmin_version = \"10.0.26100.0\"\n");
}

#[test]
fn xml_special_characters_are_escaped() {
    let m = parse("[app]\nname = \"Tom & Jerry's <App>\"\n[permissions]\ncamera = \"Scan \\\"QR\\\" & <codes>\"\n");
    assert_eq!(plist(&m.emit_ios_info_plist(&info()))["NSCameraUsageDescription"], "Scan \"QR\" & <codes>");
    let xml = appx(&m, "a&b.exe");
    let doc = roxmltree::Document::parse(&xml).expect("escaped manifest parses");
    let identity = doc.descendants().find(|n| n.has_tag_name("Identity")).expect("Identity");
    // DN separators are stripped from the default publisher.
    assert_eq!(identity.attribute("Publisher"), Some("CN=Tom & Jerry's App"));
}
