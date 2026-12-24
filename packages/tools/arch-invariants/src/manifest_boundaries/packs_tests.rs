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
    .product(name: "NativeViewWatchOS", package: "watchos"),
    .product(name: "NativeViewClipboardApple", package: "clipboard"),
    .product(name: "VideoHybridAbi", package: "video"),
    .product(name: "NativeViewVideoApple", package: "video"),
    .product(name: "NativeViewSvgWatchOS", package: "svg"),
    .product(name: "NativeViewChartsWatchOS", package: "charts"),
]
let testOnlyVisualAppleDeps: [Target.Dependency] = [
    .product(name: "NativeViewSvgApple", package: "svg"),
    .product(name: "NativeViewChartsApple", package: "charts"),
]
let deps = [
    .package(path: "../../backends/watchos"),
] + (osModules + visualModules).map { .package(path: "../../modules/\($0)") }
"#;
    let reg_ok = r#"
import NativeViewWatchOS
import NativeViewSvgWatchOS
import NativeViewChartsWatchOS
public enum NvStandardComponents {
    public static func register(on registry: NvSwiftUIComponentRegistry) {
        registry.register([NvSvgPaintComponent(), NvChartPaintComponent()])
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

    // Drop NvChartPaintComponent registration -> flagged.
    let reg_missing =
        "import NativeViewWatchOS\nimport NativeViewSvgWatchOS\nregistry.register([NvSvgPaintComponent()])\n";
    let mut v2 = Vec::new();
    validate_swift_pack(pkg, reg_missing, &tracked, &mut v2);
    assert!(v2.iter().any(|x| x.reason.contains("NativeViewChartsWatchOS")));

    // Missing Package.swift on disk -> flagged.
    let partial: BTreeSet<&str> = ["packages/modules/svg/Package.swift"].into_iter().collect();
    let mut v3 = Vec::new();
    validate_swift_pack(pkg, reg_ok, &partial, &mut v3);
    assert!(v3.iter().any(|x| x.reason.contains("clipboard")));

    // Undeclared package referenced by NativeView*Apple / *HybridAbi product -> flagged.
    let pkg_undeclared_hybrid = pkg.replace(
        r#"    .product(name: "NativeViewVideoApple", package: "video"),"#,
        "    .product(name: \"NativeViewVideoApple\", package: \"video\"),\n    .product(name: \"CameraHybridAbi\", package: \"camera\"),",
    );
    let mut v4 = Vec::new();
    validate_swift_pack(&pkg_undeclared_hybrid, reg_ok, &tracked, &mut v4);
    assert!(
        v4.iter().any(|x| x.reason.contains("CameraHybridAbi") && x.reason.contains("camera")),
        "expected undeclared HybridAbi package violation: {v4:#?}"
    );

    // Missing NativeView*Apple product in testOnlyVisualAppleDeps for visualModules entry -> flagged.
    let pkg_missing_apple = pkg.replace("    .product(name: \"NativeViewChartsApple\", package: \"charts\"),\n", "");
    let mut v5 = Vec::new();
    validate_swift_pack(&pkg_missing_apple, reg_ok, &tracked, &mut v5);
    assert!(
        v5.iter().any(|x| x.reason.contains("charts") && x.reason.contains("testOnlyVisualAppleDeps")),
        "expected missing visual Apple test product violation: {v5:#?}"
    );

    // Empty section parse -> never silently passes.
    let mut v6 = Vec::new();
    validate_swift_pack("// empty manifest\n", reg_ok, &tracked, &mut v6);
    for section in ["os_modules", "visual_modules", "watchos_products", "testOnlyVisualAppleDeps"] {
        assert!(
            v6.iter().any(|x| x.reason.contains(section)),
            "expected empty-section violation for `{section}`, got: {v6:#?}"
        );
    }
}

#[test]
fn swift_pack_validates_visual_products_map_tail_per_target() {
    let pkg = r#"
let osModules: [String] = ["clipboard"]
let visualModules: [String] = ["svg", "charts"]
let watchosVisualProducts: [(String, String)] = [("Svg", "svg"), ("Charts", "charts")]
let appleOnlyVisualProducts: [(String, String)] = []
let sharedTargetDeps: [Target.Dependency] = [
    .product(name: "NativeViewWatchOS", package: "watchos"),
    .product(name: "NativeViewClipboardApple", package: "clipboard"),
] + watchosVisualProducts.map { .product(name: "NativeView\($0.0)WatchOS", package: $0.1) }
let testOnlyVisualAppleDeps: [Target.Dependency] = [
    "NativeViewStandardSwift",
] + (watchosVisualProducts + appleOnlyVisualProducts).map { .product(name: "NativeView\($0.0)Apple", package: $0.1) }
let deps = [
    .package(path: "../../backends/watchos"),
] + (osModules + visualModules).map { .package(path: "../../modules/\($0)") }
"#;
    let reg_ok = r#"
import NativeViewWatchOS
import NativeViewSvgWatchOS
import NativeViewChartsWatchOS
public enum NvStandardComponents {
    public static func register(on registry: NvSwiftUIComponentRegistry) {
        registry.register([NvSvgPaintComponent(), NvChartPaintComponent()])
    }
}
"#;
    let tracked: BTreeSet<&str> = [
        "packages/modules/clipboard/Package.swift",
        "packages/modules/svg/Package.swift",
        "packages/modules/charts/Package.swift",
    ]
    .into_iter()
    .collect();

    let mut clean = Vec::new();
    validate_swift_pack(pkg, reg_ok, &tracked, &mut clean);
    assert!(clean.is_empty(), "expected clean visualProducts.map pack, got: {clean:#?}");

    // Deleting sharedTargetDeps `+ watchosVisualProducts.map { ... }` while testOnlyVisualAppleDeps keeps it -> must fail.
    let drop_shared_tail = pkg.replace(
        r#" + watchosVisualProducts.map { .product(name: "NativeView\($0.0)WatchOS", package: $0.1) }"#,
        "",
    );
    let mut v_shared = Vec::new();
    validate_swift_pack(&drop_shared_tail, reg_ok, &tracked, &mut v_shared);
    assert!(
        v_shared.iter().any(|x| x.reason.contains("watchos_products") || x.reason.contains("sharedTargetDeps")),
        "deleting sharedTargetDeps watchosVisualProducts.map tail must fail: {v_shared:#?}"
    );

    // Deleting testOnlyVisualAppleDeps `+ (watchosVisualProducts + appleOnlyVisualProducts).map { ... }` while sharedTargetDeps keeps it -> must fail.
    let drop_test_tail = pkg.replace(
        r#" + (watchosVisualProducts + appleOnlyVisualProducts).map { .product(name: "NativeView\($0.0)Apple", package: $0.1) }"#,
        "",
    );
    let mut v_test = Vec::new();
    validate_swift_pack(&drop_test_tail, reg_ok, &tracked, &mut v_test);
    assert!(
        v_test.iter().any(|x| x.reason.contains("testOnlyVisualAppleDeps")),
        "deleting testOnlyVisualAppleDeps visualProducts.map tail must fail: {v_test:#?}"
    );

    // Wrong template suffix on sharedTargetDeps (`Apple` instead of `WatchOS`) -> must fail.
    let wrong_shared_suffix = pkg.replace(
        r#"NativeView\($0.0)WatchOS"#,
        r#"NativeView\($0.0)Apple"#,
    );
    let mut v_wrong_shared = Vec::new();
    validate_swift_pack(&wrong_shared_suffix, reg_ok, &tracked, &mut v_wrong_shared);
    assert!(
        v_wrong_shared
            .iter()
            .any(|x| x.reason.contains("sharedTargetDeps") && x.reason.contains("WatchOS")),
        "wrong template suffix on sharedTargetDeps must fail: {v_wrong_shared:#?}"
    );

    // Wrong template suffix on testOnlyVisualAppleDeps (`WatchOS` instead of `Apple`) -> must fail.
    let wrong_test_suffix = pkg.replace(
        r#"NativeView\($0.0)Apple"#,
        r#"NativeView\($0.0)WatchOS"#,
    );
    let mut v_wrong_test = Vec::new();
    validate_swift_pack(&wrong_test_suffix, reg_ok, &tracked, &mut v_wrong_test);
    assert!(
        v_wrong_test
            .iter()
            .any(|x| x.reason.contains("testOnlyVisualAppleDeps") && x.reason.contains("Apple")),
        "wrong template suffix on testOnlyVisualAppleDeps must fail: {v_wrong_test:#?}"
    );
}

#[test]
fn android_pack_catches_unregistered_component_settings_drift_and_mismatched_reg_android() {
    let settings = r#"
includeBuild("../../modules/svg/android") { name = "nativeview-svg-android" }
includeBuild("../../modules/svg/compose") { name = "nativeview-svg-compose" }
includeBuild("../../modules/clipboard/android") { name = "nativeview-clipboard-android" }
includeBuild("../../modules/haptics/android") { name = "nativeview-haptics-android" }
includeBuild("../../modules/haptics/compose") { name = "nativeview-haptics-compose" }
"#;
    let build = r#"
dependencies {
    api("io.github.nativeview:nativeview-host-java")
    api("io.github.nativeview:nativeview-svg-android")
    api("io.github.nativeview:nativeview-svg-compose")
    api("io.github.nativeview:nativeview-clipboard-android")
    api("io.github.nativeview:nativeview-haptics-android")
    api("io.github.nativeview:nativeview-haptics-compose")
}
"#;
    let reg_ok = r#"
object NvStandardAndroidComponents {
    fun composeRegistry() = r.register(NvSvgComposeComponent())
    fun androidRegistry() = r.register(NvSvgAndroidComponent())
}
"#;
    let tracked: BTreeSet<&str> = [
        "packages/modules/svg/android/build.gradle.kts",
        "packages/modules/svg/compose/build.gradle.kts",
        "packages/modules/svg/compose/src/main/kotlin/io/github/nativeview/modules/svg/compose/NvSvgComposeComponent.kt",
        "packages/modules/clipboard/android/build.gradle.kts",
        "packages/modules/haptics/android/build.gradle.kts",
        "packages/modules/haptics/compose/build.gradle.kts",
        "packages/modules/haptics/compose/src/main/kotlin/io/github/nativeview/haptics/compose/ComposeHapticsPerformer.kt",
    ]
    .into_iter()
    .collect();

    let mut v = Vec::new();
    validate_android_pack(build, settings, reg_ok, &tracked, &mut v);
    assert!(v.is_empty(), "expected clean android pack, got: {v:#?}");

    let reg_missing = "object NvStandardAndroidComponents { fun composeRegistry() = r.register(NvSvgComposeComponent()) }";
    let mut v2 = Vec::new();
    validate_android_pack(build, settings, reg_missing, &tracked, &mut v2);
    assert!(v2.iter().any(|x| x.reason.contains("androidRegistry")));

    let build_extra = r#"
dependencies {
    api("io.github.nativeview:nativeview-svg-android")
    api("io.github.nativeview:nativeview-svg-compose")
    api("io.github.nativeview:nativeview-canvas-compose")
}
"#;
    let mut v3 = Vec::new();
    validate_android_pack(build_extra, settings, reg_ok, &tracked, &mut v3);
    assert!(v3.iter().any(|x| x.reason.contains("nativeview-canvas-compose")));

    // Mismatched reg_android: registering an Android component whose nativeview-*-android dep is absent.
    let reg_extra_android = r#"
object NvStandardAndroidComponents {
    fun composeRegistry() = r.register(NvSvgComposeComponent())
    fun androidRegistry() = r.register(NvSvgAndroidComponent()).register(NvGhostAndroidComponent())
}
"#;
    let mut v4 = Vec::new();
    validate_android_pack(build, settings, reg_extra_android, &tracked, &mut v4);
    assert!(
        v4.iter().any(|x| x.reason.contains("ghost") && x.reason.contains("nativeview-*-android")),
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
  nativeview_flutter:
    path: ../../backends/flutter
  nativeview_svg_flutter:
    path: ../../modules/svg/flutter
  nativeview_blur_flutter:
    path: ../../modules/blur/flutter
  nativeview_text_input_flutter:
    path: ../../modules/text-input/flutter
  nativeview_clipboard_dart:
    path: ../../modules/clipboard/dart
dev_dependencies:
  flutter_test:
    sdk: flutter
"#;
    let lib_ok = r#"
export 'package:nativeview_flutter/nativeview_flutter.dart';
export 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';
export 'package:nativeview_blur_flutter/nativeview_blur_flutter.dart';
export 'package:nativeview_text_input_flutter/nativeview_text_input_flutter.dart';
export 'package:nativeview_clipboard_dart/nativeview_clipboard_dart.dart';
"#;
    let painters_ok = r#"
import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';
import 'package:nativeview_blur_flutter/nativeview_blur_flutter.dart';
import 'package:nativeview_text_input_flutter/nativeview_text_input_flutter.dart';
void register() {
  target.add(NvSvgTablePainter());
  target.add(NvTextInputTablePainter());
  layers.add(NvBlurTableLayerPainter());
  overlays.add(const NvTextInputFlutterOverlay());
}
"#;
    let tracked: BTreeSet<&str> = [
        "packages/modules/svg/flutter/pubspec.yaml",
        "packages/modules/blur/flutter/pubspec.yaml",
        "packages/modules/text-input/flutter/pubspec.yaml",
        "packages/modules/text-input/flutter/lib/src/overlay.dart",
        "packages/modules/clipboard/dart/pubspec.yaml",
    ]
    .into_iter()
    .collect();

    let mut v = Vec::new();
    validate_flutter_pack(pubspec, lib_ok, painters_ok, &tracked, &mut v);
    assert!(v.is_empty(), "expected clean flutter pack, got: {v:#?}");

    // Deleting NvTextInputFlutterOverlay() while keeping NvTextInputTablePainter() must fail!
    let painters_no_overlay = painters_ok.replace("  overlays.add(const NvTextInputFlutterOverlay());\n", "");
    let mut v_ov = Vec::new();
    validate_flutter_pack(pubspec, lib_ok, &painters_no_overlay, &tracked, &mut v_ov);
    assert!(
        v_ov.iter().any(|x| x.reason.contains("registered_overlays") || x.reason.contains("FlutterOverlay")),
        "deleting NvTextInputFlutterOverlay must fail: {v_ov:#?}"
    );

    let painters_missing = "import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';\nvoid r() { target.add(NvSvgTablePainter()); }";
    let mut v2 = Vec::new();
    validate_flutter_pack(pubspec, lib_ok, painters_missing, &tracked, &mut v2);
    assert!(v2.iter().any(|x| x.reason.contains("nativeview_blur_flutter")));

    let lib_missing = "export 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';\nexport 'package:nativeview_blur_flutter/nativeview_blur_flutter.dart';";
    let mut v3 = Vec::new();
    validate_flutter_pack(pubspec, lib_missing, painters_ok, &tracked, &mut v3);
    assert!(v3.iter().any(|x| x.reason.contains("nativeview_clipboard_dart")));

    // Dart Pub Workspace versioned dependencies (`^0.1.0`) resolve identically to `path:` entries.
    let pubspec_ws = r#"
resolution: workspace
dependencies:
  flutter:
    sdk: flutter
  nativeview_flutter: ^0.1.0
  nativeview_host: ^0.1.0
  nativeview_svg_flutter: ^0.1.0
  nativeview_blur_flutter: ^0.1.0
  nativeview_text_input_flutter: ^0.1.0
  nativeview_clipboard_dart: ^0.1.0
dev_dependencies:
  flutter_test:
    sdk: flutter
"#;
    let mut v_ws = Vec::new();
    validate_flutter_pack(pubspec_ws, lib_ok, painters_ok, &tracked, &mut v_ws);
    assert!(v_ws.is_empty(), "expected clean workspace flutter pack, got: {v_ws:#?}");

    // Missing tracked pubspec.yaml for a workspace versioned dep must fail.
    let mut partial_tracked = tracked.clone();
    partial_tracked.remove("packages/modules/clipboard/dart/pubspec.yaml");
    let mut v_ws_missing = Vec::new();
    validate_flutter_pack(pubspec_ws, lib_ok, painters_ok, &partial_tracked, &mut v_ws_missing);
    assert!(
        v_ws_missing.iter().any(|x| x.reason.contains("nativeview_clipboard_dart")),
        "missing workspace module pubspec.yaml must fail: {v_ws_missing:#?}"
    );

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
