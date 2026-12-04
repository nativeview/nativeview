//! Unit tests for `[INV:pack-manifest-sync]` (`manifest_boundaries::packs`).

use std::collections::BTreeSet;

use super::{validate_android_pack, validate_flutter_pack, validate_swift_pack};

#[test]
fn swift_pack_catches_missing_registration_and_missing_disk_path() {
    let pkg = r#"
let osModules = ["clipboard"]
let visualModules = ["svg", "charts"]
let sharedTargetDeps: [Target.Dependency] = [
    .product(name: "NveSwiftUI", package: "swiftui"),
    .product(name: "NveSvgSwiftUI", package: "svg"),
    .product(name: "NveChartsSwiftUI", package: "charts"),
]
let deps = (osModules + visualModules).map { .package(path: "../../modules/\($0)") }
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
}

#[test]
fn android_pack_catches_unregistered_component_and_settings_drift() {
    let settings = r#"
includeBuild("../../modules/svg/android") { name = "nve-svg-android" }
includeBuild("../../modules/svg/compose") { name = "nve-svg-compose" }
"#;
    let build = r#"
dependencies {
    api("dev.nve:nve-host-java")
    api("dev.nve:nve-svg-android")
    api("dev.nve:nve-svg-compose")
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
}

#[test]
fn flutter_pack_catches_unregistered_painter_and_missing_export() {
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
export 'package:nve_clipboard_dart/nve_clipboard_dart.dart';
"#;
    let painters_ok = r#"
import 'package:nve_svg_flutter/nve_svg_flutter.dart';
import 'package:nve_blur_flutter/nve_blur_flutter.dart';
void register() {
  target.add(NveSvgTablePainter());
  layers.add(NveBlurTableLayerPainter());
}
"#;
    let tracked: BTreeSet<&str> = [
        "packages/modules/svg/flutter/pubspec.yaml",
        "packages/modules/blur/flutter/pubspec.yaml",
        "packages/modules/clipboard/dart/pubspec.yaml",
    ]
    .into_iter()
    .collect();

    let mut v = Vec::new();
    validate_flutter_pack(pubspec, lib_ok, painters_ok, &tracked, &mut v);
    assert!(v.is_empty(), "expected clean flutter pack, got: {v:#?}");

    let painters_missing = "import 'package:nve_svg_flutter/nve_svg_flutter.dart';\nvoid r() { target.add(NveSvgTablePainter()); }";
    let mut v2 = Vec::new();
    validate_flutter_pack(pubspec, lib_ok, painters_missing, &tracked, &mut v2);
    assert!(v2.iter().any(|x| x.reason.contains("nve_blur_flutter")));

    let lib_missing = "export 'package:nve_svg_flutter/nve_svg_flutter.dart';\nexport 'package:nve_blur_flutter/nve_blur_flutter.dart';";
    let mut v3 = Vec::new();
    validate_flutter_pack(pubspec, lib_missing, painters_ok, &tracked, &mut v3);
    assert!(v3.iter().any(|x| x.reason.contains("nve_clipboard_dart")));
}
