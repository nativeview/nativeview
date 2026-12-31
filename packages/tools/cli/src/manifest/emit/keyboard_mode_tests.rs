use nativeview_abi::keyboard::{ANDROID_META_KEYBOARD_MODE, KeyboardMode};

use super::super::{AndroidShell, ManifestAppInfo, ManifestError, NvManifest};

fn sample_info() -> ManifestAppInfo {
    ManifestAppInfo::new("demo_app", "1.0.0", "demo_app")
}

/// Parses `<meta-data .../>` tags across arbitrary whitespace/newlines and returns the
/// `android:value` matching `meta_name`, if present.
fn find_android_meta_data(xml: &str, meta_name: &str) -> Option<String> {
    let mut rest = xml;
    while let Some(start) = rest.find("<meta-data") {
        let after = &rest[start + "<meta-data".len()..];
        let end = after.find('>')?;
        let tag = &after[..end];
        rest = &after[end + 1..];
        if extract_xml_attr(tag, "android:name").as_deref() == Some(meta_name) {
            return extract_xml_attr(tag, "android:value");
        }
    }
    None
}

fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let needle = attr.as_bytes();
    let mut i = 0usize;
    while i + needle.len() < bytes.len() {
        if bytes[i..].starts_with(needle) && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            let mut j = i + needle.len();
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                    let quote = bytes[j];
                    let val_start = j + 1;
                    let mut val_end = val_start;
                    while val_end < bytes.len() && bytes[val_end] != quote {
                        val_end += 1;
                    }
                    if val_end < bytes.len() {
                        return Some(tag[val_start..val_end].to_owned());
                    }
                }
            }
        }
        i += 1;
    }
    None
}

#[test]
fn parses_and_emits_app_keyboard_mode_for_android_manifests() {
    let info = sample_info();
    let def = NvManifest::parse_toml("").expect("default manifest");
    assert_eq!(def.app.keyboard_mode, KeyboardMode::Auto);
    let def_xml = def.emit_android_manifest_xml(&info).expect("default android manifest");
    assert_eq!(
        extract_xml_attr(&def_xml, "android:windowSoftInputMode").as_deref(),
        Some("adjustNothing|stateHidden")
    );
    assert_eq!(find_android_meta_data(&def_xml, ANDROID_META_KEYBOARD_MODE), None);

    let overlay = NvManifest::parse_toml("[app]\nkeyboard_mode = \"overlay\"\n")
        .expect("overlay keyboard_mode");
    assert_eq!(overlay.app.keyboard_mode, KeyboardMode::Overlay);
    let overlay_xml = overlay.emit_android_manifest_xml(&info).expect("overlay android manifest");
    assert_eq!(
        extract_xml_attr(&overlay_xml, "android:windowSoftInputMode").as_deref(),
        Some("adjustNothing|stateHidden")
    );
    assert_eq!(
        find_android_meta_data(&overlay_xml, ANDROID_META_KEYBOARD_MODE).as_deref(),
        Some("overlay")
    );

    let resize = NvManifest::parse_toml("[app]\nkeyboard_mode = \"RESIZE\"\n")
        .expect("resize keyboard_mode");
    assert_eq!(resize.app.keyboard_mode, KeyboardMode::Resize);
    let resize_xml = resize.emit_android_manifest_xml(&info).expect("resize android manifest");
    assert_eq!(
        extract_xml_attr(&resize_xml, "android:windowSoftInputMode").as_deref(),
        Some("adjustResize|stateHidden")
    );
    assert_eq!(
        find_android_meta_data(&resize_xml, ANDROID_META_KEYBOARD_MODE).as_deref(),
        Some("resize")
    );

    let resize_view = resize
        .emit_android_manifest_xml_for(&info, AndroidShell::View)
        .expect("resize android view manifest");
    assert_eq!(
        extract_xml_attr(&resize_view, "android:windowSoftInputMode").as_deref(),
        Some("adjustResize|stateHidden")
    );
    assert_eq!(
        find_android_meta_data(&resize_view, ANDROID_META_KEYBOARD_MODE).as_deref(),
        Some("resize")
    );

    assert!(matches!(
        NvManifest::parse_toml("[app]\nkeyboard_mode = \"pan\"\n"),
        Err(ManifestError::InvalidField { field: "app.keyboard_mode", .. })
    ));

    // Apple iOS Info.plist parity (`NVKeyboardMode`).
    let ios_def = def.emit_ios_info_plist(&info);
    assert!(!ios_def.contains(nativeview_abi::keyboard::APPLE_PLIST_KEY_KEYBOARD_MODE));
    let ios_resize = resize.emit_ios_info_plist(&info);
    assert!(ios_resize.contains("<key>NVKeyboardMode</key>\n  <string>resize</string>"));
    let ios_overlay = overlay.emit_ios_info_plist(&info);
    assert!(ios_overlay.contains("<key>NVKeyboardMode</key>\n  <string>overlay</string>"));
}

#[test]
fn android_activities_handle_configuration_changes_in_place() {
    let info = sample_info();
    for pip in [false, true] {
        let manifest = NvManifest::parse_toml(&format!("[app]\npip = {pip}")).unwrap();
        for shell in [AndroidShell::View, AndroidShell::Compose] {
            let xml = manifest.emit_android_manifest_xml_for(&info, shell).unwrap();
            let activity = xml.split_once("<activity").unwrap().1.split_once('>').unwrap().0;
            let changes = extract_xml_attr(activity, "android:configChanges").unwrap_or_default();
            let handles = |name| changes.split('|').any(|value| value == name);
            for flag in [
                "orientation",
                "screenSize",
                "smallestScreenSize",
                "screenLayout",
                "keyboardHidden",
                "density",
                "fontScale",
                "uiMode",
            ] {
                assert!(handles(flag), "missing {flag} in {shell:?} pip={pip}: {activity}");
            }
        }
    }
}
