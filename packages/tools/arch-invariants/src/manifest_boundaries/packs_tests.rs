//! Unit tests for `[INV:pack-manifest-sync]` (`manifest_boundaries::packs`).

use std::collections::BTreeSet;

use super::{
    validate_android_pack, validate_flutter_pack, validate_guarded_pack_dirs, validate_swift_pack,
};

#[test]
fn swift_pack_catches_missing_registration_missing_disk_path_and_apple_hybrid_drift() {
    let pkg = r#"
let osModules: [String] = ["clipboard", "video"]
let visualModules: [String] = ["svg", "charts"]
let sharedTargetDeps: [Target.Dependency] = [
    .product(name: "NveSwiftUI", package: "swiftui"),
    .product(name: "NveClipboardApple", package: "clipboard"),
    .product(name: "VideoHybridAbi", package: "video"),
    .product(name: "NveVideoApple", package: "video"),
    .product(name: "NveSvgSwiftUI", package: "svg"),
    .product(name: "NveChartsSwiftUI", package: "charts"),
]
let testOnlyVisualAppleDeps: [Target.Dependency] = [
    .product(name: "NveSvgApple", package: "svg"),
    .product(name: "NveChartsApple", package: "charts"),
]
let deps = [
    .package(path: "../../backends/swiftui"),
] + (osModules + visualModules).map { .package(path: "../../modules/\($0)") }
"#;
    let reg_ok = r#"
import NveSwiftUI
import NveSvgSwiftUI
import NveChartsSwiftUI
public enum NveStandardComponents {
    public static func register(on registry: NveSwiftUIComponentRegistry) {
        registry.register([NveSvgPaintComponent(), NveChartPaintComponent()])
    }
}
"#;
    let tracked: BTreeSet<&str> = [
        "packages/modules/clipboard/Package.swift",
        "packages/modules/video/Package.swift",
        "packages/modules/svg/Package.swift",
        "packages/modules/charts/Package.swift",
    ]
    .into_iter()
    .collect();

    let mut v = Vec::new();
    validate_swift_pack(pkg, reg_ok, &tracked, &mut v);
    assert!(v.is_empty(), "expected clean swift pack, got: {v:#?}");

    // Drop NveChartPaintComponent registration -> flagged.
    let reg_missing =
        "import NveSwiftUI\nimport NveSvgSwiftUI\nregistry.register([NveSvgPaintComponent()])\n";
    let mut v2 = Vec::new();
    validate_swift_pack(pkg, reg_missing, &tracked, &mut v2);
    assert!(v2.iter().any(|x| x.reason.contains("NveChartsSwiftUI")));

    // Missing Package.swift on disk -> flagged.
    let partial: BTreeSet<&str> = ["packages/modules/svg/Package.swift"].into_iter().collect();
    let mut v3 = Vec::new();
    validate_swift_pack(pkg, reg_ok, &partial, &mut v3);
    assert!(v3.iter().any(|x| x.reason.contains("clipboard")));

    // Undeclared package referenced by Nve*Apple / *HybridAbi product -> flagged.
    let pkg_undeclared_hybrid = pkg.replace(
        r#"    .product(name: "NveVideoApple", package: "video"),"#,
        "    .product(name: \"NveVideoApple\", package: \"video\"),\n    .product(name: \"CameraHybridAbi\", package: \"camera\"),",
    );
    let mut v4 = Vec::new();
    validate_swift_pack(&pkg_undeclared_hybrid, reg_ok, &tracked, &mut v4);
    assert!(
        v4.iter().any(|x| x.reason.contains("CameraHybridAbi") && x.reason.contains("camera")),
        "expected undeclared HybridAbi package violation: {v4:#?}"
    );

    // Missing Nve*Apple product in testOnlyVisualAppleDeps for visualModules entry -> flagged.
    let pkg_missing_apple = pkg.replace("    .product(name: \"NveChartsApple\", package: \"charts\"),\n", "");
    let mut v5 = Vec::new();
    validate_swift_pack(&pkg_missing_apple, reg_ok, &tracked, &mut v5);
    assert!(
        v5.iter().any(|x| x.reason.contains("charts") && x.reason.contains("testOnlyVisualAppleDeps")),
        "expected missing visual Apple test product violation: {v5:#?}"
    );

    // Empty section parse -> never silently passes.
    let mut v6 = Vec::new();
    validate_swift_pack("// empty manifest\n", reg_ok, &tracked, &mut v6);
    for section in ["os_modules", "visual_modules", "swiftui_products", "testOnlyVisualAppleDeps"] {
        assert!(
            v6.iter().any(|x| x.reason.contains(section)),
            "expected empty-section violation for `{section}`, got: {v6:#?}"
        );
    }
}

#[test]
fn android_pack_catches_unregistered_component_settings_drift_and_mismatched_reg_android() {
    let settings = r#"
includeBuild("../../modules/svg/android") { name = "nve-svg-android" }
includeBuild("../../modules/svg/compose") { name = "nve-svg-compose" }
includeBuild("../../modules/clipboard/android") { name = "nve-clipboard-android" }
"#;
    let build = r#"
dependencies {
    api("dev.nve:nve-host-java")
    api("dev.nve:nve-svg-android")
    api("dev.nve:nve-svg-compose")
    api("dev.nve:nve-clipboard-android")
}
"#;
    let reg_ok = r#"
object NveStandardAndroidComponents {
    fun composeRegistry() = r.register(NveSvgComposeComponent())
    fun androidRegistry() = r.register(NveSvgAndroidComponent())
}
"#;
    let tracked: BTreeSet<&str> = [
        "packages/modules/svg/android/build.gradle.kts",
        "packages/modules/svg/compose/build.gradle.kts",
        "packages/modules/clipboard/android/build.gradle.kts",
    ]
    .into_iter()
    .collect();

    let mut v = Vec::new();
    validate_android_pack(build, settings, reg_ok, &tracked, &mut v);
    assert!(v.is_empty(), "expected clean android pack, got: {v:#?}");

    let reg_missing = "object NveStandardAndroidComponents { fun composeRegistry() = r.register(NveSvgComposeComponent()) }";
    let mut v2 = Vec::new();
    validate_android_pack(build, settings, reg_missing, &tracked, &mut v2);
    assert!(v2.iter().any(|x| x.reason.contains("androidRegistry")));

    let build_extra = r#"
dependencies {
    api("dev.nve:nve-svg-android")
    api("dev.nve:nve-svg-compose")
    api("dev.nve:nve-canvas-compose")
}
"#;
    let mut v3 = Vec::new();
    validate_android_pack(build_extra, settings, reg_ok, &tracked, &mut v3);
    assert!(v3.iter().any(|x| x.reason.contains("nve-canvas-compose")));

    // Mismatched reg_android: registering an Android component whose nve-*-android dep is absent.
    let reg_extra_android = r#"
object NveStandardAndroidComponents {
    fun composeRegistry() = r.register(NveSvgComposeComponent())
    fun androidRegistry() = r.register(NveSvgAndroidComponent()).register(NveGhostAndroidComponent())
}
"#;
    let mut v4 = Vec::new();
    validate_android_pack(build, settings, reg_extra_android, &tracked, &mut v4);
    assert!(
        v4.iter().any(|x| x.reason.contains("ghost") && x.reason.contains("nve-*-android")),
        "expected mismatched reg_android violation: {v4:#?}"
    );

    // Empty Android manifest sections must fail, never silently pass.
    let mut v5 = Vec::new();
    validate_android_pack("", "", reg_ok, &tracked, &mut v5);
    for section in ["included_modules", "api_modules", "compose_caps", "android_caps"] {
        assert!(
            v5.iter().any(|x| x.reason.contains(section)),
            "expected empty-section violation for `{section}`, got: {v5:#?}"
        );
    }
}

#[test]
fn flutter_pack_catches_unregistered_painter_deleted_overlay_and_missing_export() {
    let pubspec = r#"
dependencies:
  flutter:
    sdk: flutter
  nve_flutter:
    path: ../../backends/flutter
  nve_svg_flutter:
    path: ../../modules/svg/flutter
  nve_blur_flutter:
    path: ../../modules/blur/flutter
  nve_text_input_flutter:
    path: ../../modules/text-input/flutter
  nve_clipboard_dart:
    path: ../../modules/clipboard/dart
dev_dependencies:
  flutter_test:
    sdk: flutter
"#;
    let lib_ok = r#"
export 'package:nve_flutter/nve_flutter.dart';
export 'package:nve_svg_flutter/nve_svg_flutter.dart';
export 'package:nve_blur_flutter/nve_blur_flutter.dart';
export 'package:nve_text_input_flutter/nve_text_input_flutter.dart';
export 'package:nve_clipboard_dart/nve_clipboard_dart.dart';
"#;
    let painters_ok = r#"
import 'package:nve_svg_flutter/nve_svg_flutter.dart';
import 'package:nve_blur_flutter/nve_blur_flutter.dart';
import 'package:nve_text_input_flutter/nve_text_input_flutter.dart';
void register() {
  target.add(NveSvgTablePainter());
  target.add(NveTextInputTablePainter());
  layers.add(NveBlurTableLayerPainter());
  overlays.add(const NveTextInputFlutterOverlay());
}
"#;
    let tracked: BTreeSet<&str> = [
        "packages/modules/svg/flutter/pubspec.yaml",
        "packages/modules/blur/flutter/pubspec.yaml",
        "packages/modules/text-input/flutter/pubspec.yaml",
        "packages/modules/text-input/flutter/lib/src/text_input_flutter_overlay.dart",
        "packages/modules/clipboard/dart/pubspec.yaml",
    ]
    .into_iter()
    .collect();

    let mut v = Vec::new();
    validate_flutter_pack(pubspec, lib_ok, painters_ok, &tracked, &mut v);
    assert!(v.is_empty(), "expected clean flutter pack, got: {v:#?}");

    // Deleting NveTextInputFlutterOverlay() while keeping NveTextInputTablePainter() must fail!
    let painters_no_overlay = painters_ok.replace("  overlays.add(const NveTextInputFlutterOverlay());\n", "");
    let mut v_ov = Vec::new();
    validate_flutter_pack(pubspec, lib_ok, &painters_no_overlay, &tracked, &mut v_ov);
    assert!(
        v_ov.iter().any(|x| x.reason.contains("registered_overlays") || x.reason.contains("FlutterOverlay")),
        "deleting NveTextInputFlutterOverlay must fail: {v_ov:#?}"
    );

    let painters_missing = "import 'package:nve_svg_flutter/nve_svg_flutter.dart';\nvoid r() { target.add(NveSvgTablePainter()); }";
    let mut v2 = Vec::new();
    validate_flutter_pack(pubspec, lib_ok, painters_missing, &tracked, &mut v2);
    assert!(v2.iter().any(|x| x.reason.contains("nve_blur_flutter")));

    let lib_missing = "export 'package:nve_svg_flutter/nve_svg_flutter.dart';\nexport 'package:nve_blur_flutter/nve_blur_flutter.dart';";
    let mut v3 = Vec::new();
    validate_flutter_pack(pubspec, lib_missing, painters_ok, &tracked, &mut v3);
    assert!(v3.iter().any(|x| x.reason.contains("nve_clipboard_dart")));

    // Empty pubspec/painters must fail every non-empty assertion.
    let mut v4 = Vec::new();
    validate_flutter_pack("name: empty\n", "", "", &tracked, &mut v4);
    for section in ["deps", "component_pkgs", "registered_painters", "registered_overlays"] {
        assert!(
            v4.iter().any(|x| x.reason.contains(section)),
            "expected empty-section violation for `{section}`, got: {v4:#?}"
        );
    }
}

#[test]
fn guarded_pack_dirs_catches_unguarded_pack_directory() {
    let ok = vec![
        "standard-android".to_string(),
        "standard-flutter".to_string(),
        "standard-swift".to_string(),
    ];
    let mut v = Vec::new();
    validate_guarded_pack_dirs(&ok, &mut v);
    assert!(v.is_empty(), "expected clean guarded pack dirs, got: {v:#?}");

    let mut extra = ok;
    extra.push("standard-web".to_string());
    let mut v2 = Vec::new();
    validate_guarded_pack_dirs(&extra, &mut v2);
    assert_eq!(v2.len(), 1);
    assert!(v2[0].reason.contains("packages/packs/standard-web"));
}
