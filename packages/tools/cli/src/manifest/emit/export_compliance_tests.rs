//! Unit tests for Apple App Store export compliance `Info.plist` emission
//! (`ITSAppUsesNonExemptEncryption` and `ITSEncryptionExportComplianceCode`).

use std::collections::BTreeMap;

use crate::manifest::{ManifestAppInfo, ManifestError, NvManifest};

fn sample_info() -> ManifestAppInfo {
    ManifestAppInfo::new("demo-app", "0.1.0", "demo_app")
}

/// Parses the top-level `<dict>` of a plist into key -> (`"true"`, `"false"`, or string text).
fn parse_plist_dict(xml: &str) -> BTreeMap<String, String> {
    let opts = roxmltree::ParsingOptions { allow_dtd: true, ..roxmltree::ParsingOptions::default() };
    let doc = roxmltree::Document::parse_with_options(xml, opts).expect("well-formed plist XML");
    let dict = doc.root_element().children().find(|n| n.has_tag_name("dict")).expect("root <dict>");
    let nodes: Vec<_> = dict.children().filter(roxmltree::Node::is_element).collect();
    assert_eq!(nodes.len() % 2, 0, "plist <dict> must contain key/value pairs");
    nodes
        .chunks(2)
        .map(|pair| {
            let val = match pair[1].tag_name().name() {
                "true" | "false" => pair[1].tag_name().name().to_owned(),
                _ => pair[1].text().unwrap_or_default().to_owned(),
            };
            (pair[0].text().unwrap_or_default().to_owned(), val)
        })
        .collect()
}

fn all_apple_plists(manifest: &NvManifest, info: &ManifestAppInfo) -> Vec<(&'static str, String)> {
    let mut plists = vec![
        ("macos", manifest.emit_macos_info_plist(info, None)),
        ("ios", manifest.emit_ios_info_plist(info)),
        ("ios-sim", manifest.emit_ios_sim_info_plist(info)),
    ];
    if let Some(clip) = manifest.emit_ios_app_clip_info_plist(info) {
        plists.push(("ios-clip", clip));
    }
    if let Some(clip_sim) = manifest.emit_ios_app_clip_sim_info_plist(info) {
        plists.push(("ios-clip-sim", clip_sim));
    }
    plists
}

#[cfg(target_os = "macos")]
fn assert_plutil_lint(label: &str, xml: &str) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(format!("{label}.plist"));
    std::fs::write(&path, xml).expect("write plist");
    let output = std::process::Command::new("plutil")
        .args(["-lint", &path.display().to_string()])
        .output()
        .expect("invoke plutil");
    assert!(
        output.status.success(),
        "plutil -lint failed for {label}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn default_manifest_emits_non_exempt_encryption_false_across_all_apple_plists() {
    let info = sample_info();
    let empty = NvManifest::parse_toml("").expect("empty manifest");
    assert_eq!(empty, NvManifest::default());
    assert!(!empty.apple.uses_non_exempt_encryption);
    assert_eq!(empty.apple.export_compliance_code, None);

    let with_clip = NvManifest::parse_toml("[apple.app_clip]\n").expect("manifest with app clip");
    assert!(!with_clip.apple.uses_non_exempt_encryption);
    assert_eq!(with_clip.apple.export_compliance_code, None);

    let plists = all_apple_plists(&with_clip, &info);
    assert_eq!(plists.len(), 5);
    for (label, xml) in &plists {
        assert!(
            xml.contains("<key>ITSAppUsesNonExemptEncryption</key>\n  <false/>"),
            "{label} Info.plist must default ITSAppUsesNonExemptEncryption to false"
        );
        assert!(
            !xml.contains("ITSEncryptionExportComplianceCode"),
            "{label} Info.plist must omit ITSEncryptionExportComplianceCode by default"
        );
        let dict = parse_plist_dict(xml);
        assert_eq!(dict.get("ITSAppUsesNonExemptEncryption").map(String::as_str), Some("false"));
        assert!(!dict.contains_key("ITSEncryptionExportComplianceCode"));
        #[cfg(target_os = "macos")]
        assert_plutil_lint(label, xml);
    }
}

#[test]
fn explicit_true_and_export_compliance_code_emit_across_all_apple_plists() {
    let info = sample_info();

    // Explicit `uses_non_exempt_encryption = true` without a compliance code.
    let no_code = NvManifest::parse_toml(
        r#"
[apple]
uses_non_exempt_encryption = true

[apple.app_clip]
"#,
    )
    .expect("valid manifest with uses_non_exempt_encryption = true");
    assert!(no_code.apple.uses_non_exempt_encryption);
    assert_eq!(no_code.apple.export_compliance_code, None);
    for (label, xml) in all_apple_plists(&no_code, &info) {
        let dict = parse_plist_dict(&xml);
        assert_eq!(
            dict.get("ITSAppUsesNonExemptEncryption").map(String::as_str),
            Some("true"),
            "{label}"
        );
        assert!(!dict.contains_key("ITSEncryptionExportComplianceCode"), "{label}");
        #[cfg(target_os = "macos")]
        assert_plutil_lint(label, &xml);
    }

    // Explicit `uses_non_exempt_encryption = true` with `export_compliance_code`.
    let with_code = NvManifest::parse_toml(
        r#"
[apple]
uses_non_exempt_encryption = true
export_compliance_code = "  12345678-abcd-1234-abcd-1234567890ab  "

[apple.app_clip]
"#,
    )
    .expect("valid manifest with export_compliance_code");
    assert!(with_code.apple.uses_non_exempt_encryption);
    assert_eq!(
        with_code.apple.export_compliance_code.as_deref(),
        Some("12345678-abcd-1234-abcd-1234567890ab")
    );
    for (label, xml) in all_apple_plists(&with_code, &info) {
        let dict = parse_plist_dict(&xml);
        assert_eq!(
            dict.get("ITSAppUsesNonExemptEncryption").map(String::as_str),
            Some("true"),
            "{label}"
        );
        assert_eq!(
            dict.get("ITSEncryptionExportComplianceCode").map(String::as_str),
            Some("12345678-abcd-1234-abcd-1234567890ab"),
            "{label}"
        );
        #[cfg(target_os = "macos")]
        assert_plutil_lint(label, &xml);
    }

    // Setting `export_compliance_code` alone implies `uses_non_exempt_encryption = true`.
    let implied = NvManifest::parse_toml(
        r#"
[apple]
export_compliance_code = "CCATS-A&B<1>"
"#,
    )
    .expect("export_compliance_code implies uses_non_exempt_encryption = true");
    assert!(implied.apple.uses_non_exempt_encryption);
    let ios_xml = implied.emit_ios_info_plist(&info);
    assert!(ios_xml.contains("<key>ITSAppUsesNonExemptEncryption</key>\n  <true/>"));
    assert!(ios_xml.contains("<key>ITSEncryptionExportComplianceCode</key>\n  <string>CCATS-A&amp;B&lt;1&gt;</string>"));
    let dict = parse_plist_dict(&ios_xml);
    assert_eq!(dict.get("ITSEncryptionExportComplianceCode").map(String::as_str), Some("CCATS-A&B<1>"));
    #[cfg(target_os = "macos")]
    assert_plutil_lint("ios-escaped-code", &ios_xml);
}

#[test]
fn rejects_contradictory_or_malformed_export_compliance_code() {
    // Contradiction: `uses_non_exempt_encryption = false` + `export_compliance_code`.
    let err = NvManifest::parse_toml(
        r#"
[apple]
uses_non_exempt_encryption = false
export_compliance_code = "12345678-abcd-1234-abcd-1234567890ab"
"#,
    )
    .expect_err("cannot pair uses_non_exempt_encryption = false with export_compliance_code");
    assert!(
        matches!(err, ManifestError::InvalidField { field: "apple.export_compliance_code", .. }),
        "unexpected error: {err}"
    );

    // Empty, whitespace-only, embedded whitespace, and control characters.
    for bad in ["", "   ", "abc 123", "abc\t123", "abc\n123", "abc\u{0007}"] {
        let toml = format!(
            "[apple]\nexport_compliance_code = {}\n",
            toml::Value::String(bad.to_owned())
        );
        let err = NvManifest::parse_toml(&toml)
            .expect_err(&format!("expected rejection for export_compliance_code={bad:?}"));
        assert!(
            matches!(err, ManifestError::InvalidField { field: "apple.export_compliance_code", .. }),
            "unexpected error for {bad:?}: {err}"
        );
    }
}

#[test]
fn emitter_guards_against_contradictory_or_blank_programmatic_manifest_state() {
    let info = sample_info();

    // Mutating `export_compliance_code` while `uses_non_exempt_encryption == false` must not emit the code.
    let mut contradictory = NvManifest::default();
    contradictory.apple.uses_non_exempt_encryption = false;
    contradictory.apple.export_compliance_code = Some("SHOULD-NOT-EMIT".to_owned());
    let ios_xml = contradictory.emit_ios_info_plist(&info);
    assert!(ios_xml.contains("<key>ITSAppUsesNonExemptEncryption</key>\n  <false/>"));
    assert!(!ios_xml.contains("ITSEncryptionExportComplianceCode"));

    // Whitespace-only code set programmatically on `uses_non_exempt_encryption == true` is omitted.
    let mut blank = NvManifest::default();
    blank.apple.uses_non_exempt_encryption = true;
    blank.apple.export_compliance_code = Some("   ".to_owned());
    let mac_xml = blank.emit_macos_info_plist(&info, None);
    assert!(mac_xml.contains("<key>ITSAppUsesNonExemptEncryption</key>\n  <true/>"));
    assert!(!mac_xml.contains("ITSEncryptionExportComplianceCode"));
}
