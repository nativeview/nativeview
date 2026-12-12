use super::*;

#[test]
fn platform_metadata_and_roundtrip_parsing() {
    for platform in DemoPlatform::ALL {
        assert_eq!(DemoPlatform::parse(platform.slug()), Some(platform));
        assert_eq!(
            DemoPlatform::parse(&platform.slug().to_ascii_uppercase()),
            Some(platform)
        );
        assert!(!platform.label().is_empty());
        assert!(!platform.engine_subtitle().is_empty());
    }
    assert_eq!(DemoPlatform::parse("unknown"), None);
}

#[test]
fn manifest_json_roundtrip_and_shorthand_support() {
    let mut manifest = DemoManifest::new();
    manifest.add_capture(
        "camera",
        DemoCaptureEntry::from_convention("camera", DemoPlatform::Skia, "webp", true, false, 1280, 800),
    );
    manifest.add_capture(
        "camera",
        DemoCaptureEntry::from_convention("camera", DemoPlatform::MacOs, "webp", true, true, 1440, 900),
    );

    let entries = manifest.entries_for("camera");
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].platform, DemoPlatform::MacOs);
    assert_eq!(entries[1].platform, DemoPlatform::Skia);

    let raw_json = manifest.to_json();
    let parsed = DemoManifest::from_json(&raw_json).expect("round-trip parse");
    assert_eq!(parsed, manifest);

    let shorthand = r#"{
        "demos": {
            "motion": [
                {"platform": "ios", "ext": "png", "has_dark": true, "has_light": true, "width": 390, "height": 844},
                {"platform": "android", "has_dark": true, "has_light": false}
            ]
        }
    }"#;
    let parsed_short = DemoManifest::from_json(shorthand).expect("shorthand parse");
    let motion = parsed_short.entries_for("motion");
    assert_eq!(motion.len(), 2);
    assert_eq!(
        motion[0].dark.as_deref(),
        Some("/assets/docs/demos/motion/ios-dark.png")
    );
    assert_eq!(
        motion[0].light.as_deref(),
        Some("/assets/docs/demos/motion/ios-light.png")
    );
    assert_eq!(
        motion[1].dark.as_deref(),
        Some("/assets/docs/demos/motion/android-dark.webp")
    );
    assert_eq!(motion[1].light, None);
}

#[test]
fn theme_path_fallback_and_base_path_resolution() {
    let dark_only = DemoCaptureEntry::from_convention(
        "studio",
        DemoPlatform::MacOs,
        "webp",
        true,
        false,
        1280,
        800,
    );
    let root_cfg = DocsSiteConfig::new("NV");
    let prefixed_cfg = DocsSiteConfig::new("NV").with_base_path("/nativeview");

    assert_eq!(
        dark_only.resolve_href(&root_cfg, true).as_deref(),
        Some("/assets/docs/demos/studio/macos-dark.webp")
    );
    assert_eq!(
        dark_only.resolve_href(&root_cfg, false).as_deref(),
        Some("/assets/docs/demos/studio/macos-dark.webp")
    );
    assert_eq!(
        dark_only.resolve_href(&prefixed_cfg, true).as_deref(),
        Some("/nativeview/assets/docs/demos/studio/macos-dark.webp")
    );
}

#[test]
fn json_parser_rejects_excessive_nesting_depth() {
    let deep_arrays = format!("{}{}", "[".repeat(64), "]".repeat(64));
    let err = DemoManifest::from_json(&deep_arrays).expect_err("deep arrays must fail");
    assert!(err.contains("nesting depth"), "unexpected error: {err}");

    let deep_objects = format!("{}{}{}", "{\"a\":".repeat(64), "1", "}".repeat(64));
    let err = DemoManifest::from_json(&deep_objects).expect_err("deep objects must fail");
    assert!(err.contains("nesting depth"), "unexpected error: {err}");

    // Wide sibling entries (> 32 demos) must still succeed since depth resets per container.
    let mut wide = DemoManifest::new();
    for i in 0..40 {
        wide.add_capture(
            format!("demo-{i:02}"),
            DemoCaptureEntry::from_convention("x", DemoPlatform::MacOs, "webp", true, false, 100, 100),
        );
    }
    let reparsed = DemoManifest::from_json(&wide.to_json()).expect("wide manifest ok");
    assert_eq!(reparsed.len(), 40);
}

#[test]
fn module_alias_fallback_resolution_and_exact_match_precedence() {
    let mut manifest = DemoManifest::new();
    for section in [
        "forms",
        "selection",
        "overlays",
        "layout",
        "markdown",
        "virtualization",
        "drag-drop",
        "vector",
    ] {
        manifest.add_capture(
            section,
            DemoCaptureEntry::from_convention(
                section,
                DemoPlatform::Skia,
                "webp",
                true,
                true,
                1280,
                800,
            ),
        );
    }

    // Every Kitchen Sink v2 fallback alias resolves to its section when no standalone exists.
    let expected_fallbacks = [
        ("button", "forms"),
        ("checkbox", "forms"),
        ("toggle", "forms"),
        ("slider", "forms"),
        ("stepper", "forms"),
        ("progress", "forms"),
        ("text-input", "forms"),
        ("color-picker", "forms"),
        ("date-picker", "forms"),
        ("time-picker", "forms"),
        ("segmented-control", "forms"),
        ("select", "selection"),
        ("context-menu", "overlays"),
        ("desktop-menu", "overlays"),
        ("layout-yoga", "layout"),
        ("markdown", "markdown"),
        ("virtual-list", "virtualization"),
        ("gestures", "drag-drop"),
        ("svg", "vector"),
        ("canvas", "vector"),
        ("icons", "vector"),
    ];
    for (module_slug, section) in expected_fallbacks {
        assert_eq!(
            manifest.resolve_demo_id(module_slug),
            Some(section),
            "expected {module_slug} -> {section}"
        );
        assert!(manifest.has_captures(module_slug));
        assert_eq!(
            manifest.entries_for_module(module_slug),
            manifest.entries_for_exact(section)
        );
        assert_eq!(
            manifest.entries_for(module_slug),
            manifest.entries_for_exact(section)
        );
        // `nativeview-` crate name prefix and case-insensitive input also resolve cleanly.
        let crate_name = format!("nativeview-{module_slug}");
        assert_eq!(manifest.resolve_demo_id(&crate_name), Some(section));
        assert_eq!(
            manifest.resolve_demo_id(&module_slug.to_ascii_uppercase()),
            Some(section)
        );
    }

    // Exact lookup ignores aliases for uncaptured module slugs.
    assert!(manifest.entries_for_exact("button").is_empty());
    assert!(!manifest.entries_for_exact("forms").is_empty());

    // Standalone captures take strict precedence over Kitchen Sink v2 fallbacks.
    manifest.add_capture(
        "svg",
        DemoCaptureEntry::from_convention(
            "svg",
            DemoPlatform::Web,
            "webp",
            true,
            false,
            1280,
            800,
        ),
    );
    manifest.add_capture(
        "text-input",
        DemoCaptureEntry::from_convention(
            "text-input",
            DemoPlatform::MacOs,
            "webp",
            true,
            true,
            1280,
            800,
        ),
    );
    manifest.add_capture(
        "charts",
        DemoCaptureEntry::from_convention(
            "charts",
            DemoPlatform::Skia,
            "webp",
            true,
            true,
            1280,
            800,
        ),
    );

    assert_eq!(manifest.resolve_demo_id("svg"), Some("svg"));
    assert_eq!(manifest.entries_for("svg").len(), 1);
    assert_eq!(manifest.entries_for("svg")[0].platform, DemoPlatform::Web);
    assert_eq!(manifest.resolve_demo_id("canvas"), Some("vector"));

    assert_eq!(manifest.resolve_demo_id("text-input"), Some("text-input"));
    assert_eq!(manifest.entries_for("text-input")[0].platform, DemoPlatform::MacOs);
    assert_eq!(manifest.resolve_demo_id("nativeview-text-input"), Some("text-input"));
    assert_eq!(manifest.resolve_demo_id("button"), Some("forms"));

    assert_eq!(manifest.resolve_demo_id("charts"), Some("charts"));
    assert_eq!(manifest.resolve_demo_id("nativeview-charts"), Some("charts"));

    // Unknown slugs or fallback targets absent from the manifest return None / empty.
    assert_eq!(manifest.resolve_demo_id("unknown-module"), None);
    assert_eq!(manifest.resolve_demo_id("   "), None);
    assert!(!manifest.has_captures("unknown-module"));

    let empty = DemoManifest::new();
    assert_eq!(empty.resolve_demo_id("button"), None);
    assert!(empty.entries_for_module("button").is_empty());
    assert!(!empty.has_captures("button"));
}
