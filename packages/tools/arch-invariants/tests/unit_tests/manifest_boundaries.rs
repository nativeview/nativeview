//! Unit and mutation tests for multi-language `[INV:module-and-host-boundaries]`
//! (`manifest_boundaries`).

use nativeview_arch_invariants::manifest_boundaries::baseline::{
    BoundaryBaselineRow, BoundarySlice, HOST_SDK_TARGETS_BASELINE, PACKAGES_TO_HOSTS_BASELINE,
    TRANSITIONAL_ALLOWED_TARGETS, TRANSITIONAL_BACKEND_MODULE_DEPS,
};
use nativeview_arch_invariants::manifest_boundaries::check_manifest_boundaries;
use nativeview_arch_invariants::Violation;

#[test]
fn strict_mode_m3b_baselines_are_locked_empty() {
    assert!(
        PACKAGES_TO_HOSTS_BASELINE.is_empty(),
        "PACKAGES_TO_HOSTS_BASELINE must stay empty after M3b-5: {PACKAGES_TO_HOSTS_BASELINE:?}"
    );
    assert!(
        HOST_SDK_TARGETS_BASELINE.is_empty(),
        "HOST_SDK_TARGETS_BASELINE must stay empty after M3b-5: {HOST_SDK_TARGETS_BASELINE:?}"
    );
    assert!(
        TRANSITIONAL_BACKEND_MODULE_DEPS
            .iter()
            .all(|r| r.retired_by == BoundarySlice::M4_4 && TRANSITIONAL_ALLOWED_TARGETS.contains(&r.target)),
        "only M4-4 transitional PRIVATE svg_cxx/canvas_cxx CMake links may remain: {TRANSITIONAL_BACKEND_MODULE_DEPS:?}"
    );
}

fn run(
    entries: &[(&str, &str)],
    pkg_to_hosts: &[BoundaryBaselineRow],
    host_sdks: &[BoundaryBaselineRow],
    transitional: &[BoundaryBaselineRow],
) -> Vec<Violation> {
    let files: Vec<String> = entries.iter().map(|(p, _)| (*p).to_string()).collect();
    check_manifest_boundaries(
        &files,
        |rel| entries.iter().find(|(p, _)| *p == rel).map(|(_, s)| (*s).to_string()),
        pkg_to_hosts,
        host_sdks,
        transitional,
    )
}

fn b_row(manifest: &'static str, target: &'static str, retired_by: BoundarySlice) -> BoundaryBaselineRow {
    BoundaryBaselineRow {
        manifest,
        target,
        retired_by,
        why: "synthetic baseline row for boundary mutation test",
    }
}

#[test]
fn bans_packages_to_hosts_across_all_languages_and_catches_stale_baseline() {
    let clean = run(
        &[
            (
                "packages/modules/accessibility/windows/Cargo.toml",
                "[package]\nname = \"nv-a11y\"\ndescription = \"Bridge for hosts/windows-shell\"\n",
            ),
            (
                "packages/modules/camera/flutter/pubspec.yaml",
                "name: nativeview_camera_flutter\ndescription: >-\n  Uses hosts/flutter-plugin hook.\ndependencies:\n  nativeview_flutter:\n    path: ../../../backends/flutter\n",
            ),
            (
                "packages/modules/blur/Package.swift",
                "// hosts/apple-common in comment only\nlet package = Package(dependencies: [.package(path: \"../../backends/apple\")])\n",
            ),
            (
                "packages/modules/camera/apple/CMakeLists.txt",
                "# ${NV_REPO_ROOT}/hosts/apple-common in comment only\nadd_library(nv_cam STATIC cam.mm)\n",
            ),
        ],
        &[],
        &[],
        &[],
    );
    assert!(clean.is_empty(), "comments and descriptions must not false-positive: {clean:?}");

    let bad = run(
        &[
            (
                "packages/modules/foo/Cargo.toml",
                "[dependencies]\nh = { path = \"../../../hosts/web-shell\" }\n",
            ),
            (
                "packages/modules/foo/Package.swift",
                "let package = Package(dependencies: [.package(path: \"../../../hosts/apple-common\")])\n",
            ),
            (
                "packages/modules/foo/android/build.gradle.kts",
                "dependencies { compileOnly(\"io.github.nativeview:compose-kit\") }\n",
            ),
            (
                "packages/modules/foo/flutter/pubspec.yaml",
                "name: foo\ndependencies:\n  nativeview_flutter:\n    path: ../../../../hosts/flutter-plugin\n",
            ),
            (
                "packages/modules/foo/apple/CMakeLists.txt",
                "set(DIR \"${NV_REPO_ROOT}/hosts/apple-common\")\n",
            ),
            (
                "cxx/cmake/NvModuleCxx.cmake",
                "target_include_directories(t PRIVATE \"${_repo_root}/hosts/apple-common\")\n",
            ),
        ],
        &[],
        &[],
        &[],
    );
    assert_eq!(bad.len(), 6, "every language must be caught: {bad:?}");

    // Baselining a real violation passes; removing the violation makes the baseline row stale.
    let baseline = [b_row(
        "packages/modules/foo/flutter/pubspec.yaml",
        "hosts/flutter-plugin",
        BoundarySlice::M4_4,
    )];
    let ok = run(
        &[(
            "packages/modules/foo/flutter/pubspec.yaml",
            "name: foo\ndependencies:\n  nativeview_flutter:\n    path: ../../../../hosts/flutter-plugin\n",
        )],
        &baseline,
        &[],
        &[],
    );
    assert!(ok.is_empty(), "{ok:?}");

    let stale = run(
        &[(
            "packages/modules/foo/flutter/pubspec.yaml",
            "name: foo\ndependencies:\n  nativeview_flutter:\n    path: ../../../backends/flutter\n",
        )],
        &baseline,
        &[],
        &[],
    );
    assert!(
        stale.iter().any(|v| v.reason.contains("stale PACKAGES_TO_HOSTS_BASELINE") && v.reason.contains("M4-4")),
        "retired baseline row must fail as stale: {stale:?}"
    );
}

#[test]
fn bans_backends_to_modules_with_private_svg_canvas_transitional_support() {
    // Multi-language violations in packages/backends/** -> packages/modules/**.
    let bad = run(
        &[
            (
                "packages/backends/skia-desktop/Cargo.toml",
                "[dependencies]\nnativeview-svg = { path = \"../../modules/svg\" }\n",
            ),
            (
                "packages/backends/swiftui/Package.swift",
                "let package = Package(dependencies: [.package(path: \"../../modules/clipboard\")])\n",
            ),
            (
                "packages/backends/compose/build.gradle.kts",
                "val m = nvRepoRoot.resolve(\"packages/modules/linking/android\")\n",
            ),
            (
                "packages/backends/flutter/pubspec.yaml",
                "name: nativeview_flutter\ndependencies:\n  nativeview_clipboard:\n    path: ../../modules/clipboard/dart\n",
            ),
            (
                "packages/backends/qt/CMakeLists.txt",
                "target_link_libraries(nv_backend_qt PRIVATE nv::host_cxx nv::runtime nv::camera_qt)\nnv_link_qt_os_modules(nv_backend_qt)\n",
            ),
        ],
        &[],
        &[],
        &[],
    );
    assert_eq!(bad.len(), 6, "all 5 languages + os-module macro must fail: {bad:?}");

    // Transitional PRIVATE svg_cxx/canvas_cxx: fails unless listed, passes when listed PRIVATE,
    // ALWAYS fails if PUBLIC/INTERFACE, and fails as stale once removed.
    let private_cmake = (
        "packages/backends/apple/CMakeLists.txt",
        "target_link_libraries(nv_backend_apple\n  PUBLIC nv::host_cxx nv::runtime\n  PRIVATE nv::svg_cxx nv::canvas_cxx)\ntarget_link_libraries(nv_backend_apple_test PRIVATE nv::svg_cxx_fixture)\n",
    );
    let unbaselined = run(&[private_cmake], &[], &[], &[]);
    assert_eq!(unbaselined.len(), 2, "unlisted PRIVATE svg/canvas must fail: {unbaselined:?}");

    let trans = [
        b_row("packages/backends/apple/CMakeLists.txt", "nv::svg_cxx", BoundarySlice::M4_4),
        b_row("packages/backends/apple/CMakeLists.txt", "nv::canvas_cxx", BoundarySlice::M4_4),
    ];
    let allowed = run(&[private_cmake], &[], &[], &trans);
    assert!(allowed.is_empty(), "listed PRIVATE svg/canvas + test fixture must pass: {allowed:?}");

    let public_cmake = (
        "packages/backends/apple/CMakeLists.txt",
        "target_link_libraries(nv_backend_apple PUBLIC nv::svg_cxx PRIVATE nv::canvas_cxx)\n",
    );
    let public_v = run(&[public_cmake], &[], &[], &trans);
    assert!(
        public_v.iter().any(|v| v.reason.contains("must be `PRIVATE`")),
        "PUBLIC transitional svg_cxx must fail even if allowlisted: {public_v:?}"
    );

    let stale = run(
        &[(
            "packages/backends/apple/CMakeLists.txt",
            "target_link_libraries(nv_backend_apple PUBLIC nv::host_cxx nv::runtime)\n",
        )],
        &[],
        &[],
        &trans,
    );
    assert_eq!(
        stale.iter().filter(|v| v.reason.contains("stale TRANSITIONAL_BACKEND_MODULE_DEPS")).count(),
        2,
        "stale transitional entries must fail: {stale:?}"
    );

    // Disallowed non-svg/canvas target in transitional table is rejected.
    let bad_trans = [b_row("packages/backends/apple/CMakeLists.txt", "nv::camera_apple", BoundarySlice::M4_4)];
    let bad_trans_v = run(&[private_cmake], &[], &[], &bad_trans);
    assert!(
        bad_trans_v.iter().any(|v| v.reason.contains("TRANSITIONAL_BACKEND_MODULE_DEPS may only list PRIVATE")),
        "{bad_trans_v:?}"
    );
}

#[test]
fn bans_host_sdk_library_targets_outside_approved_thin_shells() {
    // Approved thin shells and test/imported targets pass cleanly.
    let approved = run(
        &[
            ("hosts/skia-shell/Cargo.toml", "[package]\nname = \"nativeview-skia-shell\"\n[[bin]]\nname = \"nativeview-skia-shell\"\n"),
            ("hosts/web-shell/Cargo.toml", "[package]\nname = \"nativeview-web-shell\"\n[lib]\ncrate-type = [\"rlib\"]\n"),
            (
                "hosts/android-shell/CMakeLists.txt",
                "add_library(nv_android_shell SHARED jni.cpp)\nadd_library(nv_mock_app MODULE tests/mock.cpp)\n",
            ),
            (
                "hosts/windows-shell/CMakeLists.txt",
                "add_library(nativeview_accessibility_windows SHARED IMPORTED GLOBAL)\nadd_library(nv_rnw_component STATIC NvRnwComponentView.cpp)\nadd_executable(nv_windows_shell main.cpp)\n",
            ),
        ],
        &[],
        &[],
        &[],
    );
    assert!(approved.is_empty(), "approved thin shells must pass: {approved:?}");

    // New library targets in hosts/ across all 5 languages fail.
    let bad = run(
        &[
            ("hosts/new-sdk/Cargo.toml", "[package]\nname = \"nv-new-sdk\"\n"),
            ("hosts/new-swift/Package.swift", "let p = Package(products: [.library(name: \"NewSwift\", targets: [\"NewSwift\"])])\n"),
            ("hosts/new-android/build.gradle.kts", "plugins { id(\"com.android.library\") }\n"),
            ("hosts/new-flutter/pubspec.yaml", "name: nv_new_flutter\nflutter:\n  plugin:\n    platforms:\n      ios:\n        pluginClass: Foo\n"),
            ("hosts/new-qt/CMakeLists.txt", "add_library(nv_new_qt_lib STATIC foo.cpp)\n"),
        ],
        &[],
        &[],
        &[],
    );
    assert_eq!(bad.len(), 5, "all 5 host SDK library target kinds must fail: {bad:?}");

    // Baselining a host SDK target passes; deleting it makes the baseline row stale.
    let baseline = [b_row("hosts/new-swift/Package.swift", "NewSwift", BoundarySlice::M4_4)];
    let ok = run(
        &[("hosts/new-swift/Package.swift", "let p = Package(products: [.library(name: \"NewSwift\", targets: [\"NewSwift\"])])\n")],
        &[],
        &baseline,
        &[],
    );
    assert!(ok.is_empty(), "{ok:?}");

    let stale = run(&[], &[], &baseline, &[]);
    assert!(
        stale.iter().any(|v| v.reason.contains("stale HOST_SDK_TARGETS_BASELINE") && v.reason.contains("M4-4")),
        "deleted host SDK must fail as stale: {stale:?}"
    );
}

#[test]
fn catches_gradle_real_module_names_project_named_args_groovy_and_plugins() {
    let entries = [
        (
            "packages/modules/nitro-bridge/android/settings.gradle.kts",
            "rootProject.name = \"nativeview-nitro-android\"\n",
        ),
        (
            "packages/modules/svg/android/settings.gradle.kts",
            "rootProject.name = \"nativeview-svg-android\"\n",
        ),
        (
            "packages/modules/camera/android/settings.gradle.kts",
            "rootProject.name = \"nativeview-module-camera-android\"\n",
        ),
        (
            "packages/backends/compose/build.gradle.kts",
            concat!(
                "dependencies {\n",
                "    implementation(\"io.github.nativeview:nativeview-host-java\")\n",
                "    debugImplementation(\"io.github.nativeview:nativeview-svg-android\")\n",
                "    releaseApi(\"io.github.nativeview:nativeview-nitro-android:0.1.0\")\n",
                "    testRuntimeOnly(group = \"io.github.nativeview\", name = \"nativeview-module-camera-android\")\n",
                "    api(project(\":nativeview-svg-android\"))\n",
                "}\n",
            ),
        ),
        (
            "packages/backends/android/build.gradle",
            concat!(
                "dependencies {\n",
                "    debugCompileOnly 'io.github.nativeview:nativeview-svg-android'\n",
                "    implementation group: 'io.github.nativeview', name: 'compose-kit'\n",
                "    implementation project(':modules:camera')\n",
                "}\n",
            ),
        ),
        (
            "packages/backends/android/settings.gradle.kts",
            "includeBuild(\"../../modules/svg/android\")\nincludeBuild(\"../../../hosts/compose-kit\")\n",
        ),
    ];
    let v = run(&entries, &[], &[], &[]);
    assert_eq!(v.len(), 9, "every Gradle module/host edge (Kotlin & Groovy) must be caught: {v:?}");
    assert!(
        !v.iter().any(|x| x.reason.contains("nativeview-host-java")),
        "core io.github.nativeview:nativeview-host-java must never false-positive: {v:?}"
    );

    // Expanded Gradle library plugin detection in hosts/ (Kotlin, Groovy, apply, catalog aliases).
    let host_plugins = run(
        &[
            ("hosts/a/build.gradle.kts", "plugins { id(\"java\") }\n"),
            ("hosts/b/build.gradle.kts", "plugins { id(\"org.jetbrains.kotlin.multiplatform\") }\n"),
            ("hosts/c/build.gradle.kts", "plugins { id(\"com.android.dynamic-feature\") }\n"),
            ("hosts/d/build.gradle.kts", "apply(plugin = \"com.android.library\")\n"),
            ("hosts/e/build.gradle", "apply plugin: 'java-library'\n"),
            ("hosts/f/build.gradle.kts", "plugins { alias(libs.plugins.android.library) }\n"),
            ("hosts/ok-app/build.gradle.kts", "plugins { id(\"com.android.application\")\n alias(libs.plugins.android.application) }\n"),
        ],
        &[],
        &[],
        &[],
    );
    assert_eq!(host_plugins.len(), 6, "all 6 host Gradle library plugin forms must fail and app shell pass: {host_plugins:?}");
}

#[test]
fn catches_cmake_unaliased_genex_bracket_comments_interface_helpers_and_dot_cmake() {
    let entries = [
        (
            "packages/modules/nitro-bridge/CMakeLists.txt",
            "add_library(nv_nitro_bridge STATIC bridge.cpp)\n",
        ),
        (
            "packages/backends/apple/CMakeLists.txt",
            concat!(
                "add_library(nv_backend_apple STATIC app.mm)\n",
                "target_link_libraries(nv_backend_apple\n",
                "  #[[ bracket comment with ) and nv::camera_apple ignored ]]\n",
                "  #[=[ nested = bracket comment ) nv_svg_cxx ignored ]=]\n",
                "  PRIVATE $<LINK_ONLY:nv::svg_cxx>\n",
                "  PUBLIC nv::canvas_cxx\n",
                "  INTERFACE nv::svg_cxx\n",
                "  PRIVATE $<$<BOOL:ON>:nv::camera_apple>\n",
                "  PRIVATE nv_svg_cxx\n",
                "  PRIVATE nv_nitro_bridge\n",
                "  PRIVATE \"../../modules/camera/libcam.a\"\n",
                "  PRIVATE \"${CMAKE_CURRENT_LIST_DIR}/../../modules/blur/libblur.a\"\n",
                "  PRIVATE nv::host_cxx nv_runtime\n",
                ")\n",
            ),
        ),
        (
            "packages/backends/apple/AppleHelpers.cmake",
            concat!(
                "nv_add_apple_os_modules()\n",
                "nv_add_os_module_specs()\n",
                "nv_add_apple_optional_modules()\n",
                "_nv_link_os_module_leaves(nv_backend_apple apple)\n",
                "set(H \"${NV_REPO_ROOT}/hosts;${PROJECT_SOURCE_DIR}/../../../hosts/swiftui-kit\")\n",
            ),
        ),
        (
            "hosts/qt-shell/ExtraLib.cmake",
            "add_library(nv_sneaky_host_lib STATIC sneaky.cpp)\n",
        ),
    ];
    let trans = [b_row(
        "packages/backends/apple/CMakeLists.txt",
        "nv::svg_cxx",
        BoundarySlice::M4_4,
    )];
    let v = run(&entries, &[], &[], &trans);
    // Expected:
    // - PRIVATE $<LINK_ONLY:nv::svg_cxx> is allowed by `trans` (NOT a violation)
    // - PUBLIC nv::canvas_cxx -> 1
    // - INTERFACE nv::svg_cxx -> 1 (non-PRIVATE even though allowlisted!)
    // - PRIVATE $<$<BOOL:ON>:nv::camera_apple> -> 1
    // - PRIVATE nv_svg_cxx (un-aliased) -> 1
    // - PRIVATE nv_nitro_bridge (un-aliased) -> 1
    // - "../../modules/camera/libcam.a" -> 1
    // - "${CMAKE_CURRENT_LIST_DIR}/../../modules/blur/libblur.a" -> 1
    // - 4 NvOsModules helpers in AppleHelpers.cmake -> 4
    // - 2 hosts refs in semicolon-separated CMake list -> 2
    // - hosts/qt-shell/ExtraLib.cmake add_library -> 1
    // Total = 14
    assert_eq!(v.len(), 14, "exact CMake violations expected: {v:#?}");
    assert!(v.iter().any(|x| x.reason.contains("`nv_svg_cxx`")), "{v:?}");
    assert!(v.iter().any(|x| x.reason.contains("`nv_nitro_bridge`")), "{v:?}");
    assert!(v.iter().any(|x| x.reason.contains("`nv::camera_apple`")), "{v:?}");
    assert!(v.iter().any(|x| x.reason.contains("`packages/modules/camera`")), "{v:?}");
    assert!(v.iter().any(|x| x.reason.contains("`packages/modules/blur`")), "{v:?}");
    assert!(v.iter().any(|x| x.reason.contains("`hosts`")), "{v:?}");
    assert!(v.iter().any(|x| x.reason.contains("`hosts/swiftui-kit`")), "{v:?}");
    assert!(v.iter().any(|x| x.reason.contains("`nv_sneaky_host_lib`")), "{v:?}");
}

#[test]
fn catches_swift_long_comment_raw_string_bounded_library_and_podspec() {
    let long_comment = "/* ".to_string() + &"x".repeat(96) + " */";
    let swift_pkg = format!(
        "let package = Package(\n\
         dependencies: [\n\
           .package({long_comment} path: #\"../../../hosts/apple-common\"#),\n\
         ],\n\
         targets: [\n\
           .binaryTarget(name: \"B\", path: \"../../modules/camera/Cam.xcframework\"),\n\
           .target(name: \"T\", cSettings: [.headerSearchPath(\"../../modules/blur/include\")]),\n\
         ]\n)\n"
    );
    let host_swift = "let p = Package(\n\
        products: [.library(targets: [\"Foo\"])],\n\
        targets: [.target(name: \"ShouldNotLeak\")]\n)\n";
    let podspec = "Pod::Spec.new do |s|\n\
        s.homepage = 'https://github.com/org/hosts/not-a-path'\n\
        s.pod_target_xcconfig = { 'HEADER_SEARCH_PATHS' => '$(PODS_TARGET_SRCROOT)/../../modules/camera/include $(PODS_TARGET_SRCROOT)/../../../hosts/apple-common' }\n\
        end\n";

    let v = run(
        &[
            ("packages/backends/apple/Package.swift", &swift_pkg),
            ("hosts/sneaky/Package.swift", host_swift),
            ("packages/backends/apple/NativeViewApple.podspec", podspec),
        ],
        &[],
        &[],
        &[],
    );
    // Package.swift: hosts/apple-common + packages/modules/camera + packages/modules/blur = 3
    // hosts/sneaky/Package.swift: <unnamed-swift-library> (NOT ShouldNotLeak) = 1
    // NativeViewApple.podspec: packages/modules/camera + hosts/apple-common (URL ignored) = 2
    assert_eq!(v.len(), 6, "{v:#?}");
    assert!(
        v.iter().any(|x| x.path == "hosts/sneaky/Package.swift" && x.reason.contains("<unnamed-swift-library>")),
        "unnamed .library(...) must not scan past `)` into `.target(name:)`: {v:?}"
    );
    assert!(
        !v.iter().any(|x| x.reason.contains("ShouldNotLeak")),
        "bounded .library(...) leaked into subsequent .target(name:): {v:?}"
    );
}

#[test]
fn handles_pubspec_flow_yaml_thin_flutter_shell_and_path_boundaries() {
    // Clean cases: thin Flutter executable shell (`lib/main.dart` only), URLs, and non-boundary `my-hosts/`.
    let clean = run(
        &[
            (
                "hosts/flutter-shell/pubspec.yaml",
                "name: nv_flutter_shell\ndependencies:\n  nativeview_flutter: { path: ../../packages/backends/flutter }\n",
            ),
            ("hosts/flutter-shell/lib/main.dart", "void main() {}\n"),
            (
                "packages/backends/qt/CMakeLists.txt",
                "set(URL \"https://example.com/hosts/foo\")\nset(LOCAL \"my-hosts/bar\")\n",
            ),
        ],
        &[],
        &[],
        &[],
    );
    assert!(clean.is_empty(), "thin Flutter shell, URLs, and non-boundary `my-hosts/` must pass: {clean:?}");

    // Bad cases: flow-style YAML deps + host Flutter shell with extra library dart file.
    let bad = run(
        &[
            (
                "packages/backends/flutter/pubspec.yaml",
                "name: nativeview_flutter\ndependencies:\n  cam: { version: '^0.1.0', path: '../../modules/camera/dart' }\n  host: { path: '../../../hosts/flutter-plugin' }\n",
            ),
            ("hosts/bad-shell/pubspec.yaml", "name: bad_shell\n"),
            ("hosts/bad-shell/lib/main.dart", "void main() {}\n"),
            ("hosts/bad-shell/lib/sdk.dart", "class Sdk {}\n"),
        ],
        &[],
        &[],
        &[],
    );
    assert_eq!(bad.len(), 3, "flow-style YAML refs + extra lib/*.dart host shell must fail: {bad:?}");
}

#[test]
fn rejects_duplicate_baseline_rows_and_short_why() {
    let dup_and_short = [
        BoundaryBaselineRow {
            manifest: "packages/modules/foo/Cargo.toml",
            target: "hosts/web-shell",
            retired_by: BoundarySlice::M4_4,
            why: "too short",
        },
        BoundaryBaselineRow {
            manifest: "packages/modules/foo/Cargo.toml",
            target: "hosts/web-shell",
            retired_by: BoundarySlice::M4_4,
            why: "duplicate baseline entry with a sufficiently long explanation",
        },
    ];
    let v = run(
        &[(
            "packages/modules/foo/Cargo.toml",
            "[dependencies]\nh = { path = \"../../../hosts/web-shell\" }\n",
        )],
        &dup_and_short,
        &[],
        &[],
    );
    assert!(
        v.iter().any(|x| x.reason.contains("duplicate PACKAGES_TO_HOSTS_BASELINE")),
        "duplicate baseline row must fail: {v:?}"
    );
    assert!(
        v.iter().any(|x| x.reason.contains("24") || x.reason.contains("why") || x.reason.contains("short")),
        "short `why` must fail: {v:?}"
    );
}

#[test]
fn gradle_plugin_apply_false_handles_single_line_multiline_and_rejects_fakes() {
    // Ignored root-project plugin declarations: single-line & multiline apply false / apply(false).
    let clean = run(
        &[
            (
                "hosts/demo/build.gradle.kts",
                concat!(
                    "plugins {\n",
                    "    id(\"com.android.library\") version \"8.13.2\" apply false\n",
                    "    id(\"org.jetbrains.kotlin.jvm\") version \"2.0.0\" apply(false)\n",
                    "    id(\"java-library\")\n",
                    "        version \"1.0\"\n",
                    "        apply false\n",
                    "    id(\"com.android.dynamic-feature\")\n",
                    "        .version(\"8.13.2\")\n",
                    "        .apply(false)\n",
                    "    alias(\n",
                    "        libs.plugins.android.library\n",
                    "    ) apply false\n",
                    "}\n",
                ),
            ),
            (
                "hosts/demo-groovy/build.gradle",
                "plugins {\n  id 'com.android.library' version '8.13.2' apply false\n}\n",
            ),
        ],
        &[],
        &[],
        &[],
    );
    assert!(clean.is_empty(), "valid apply-false declarations must not trigger: {clean:#?}");

    // Must still flag: apply true, apply(true), applyfalse (missing separator),
    // underscore-prefixed my_apply false, and applied plugin followed on next line by apply false.
    let bad = run(
        &[
            (
                "hosts/bad1/build.gradle.kts",
                "plugins { id(\"com.android.library\") version \"8.13.2\" apply true }\n",
            ),
            (
                "hosts/bad2/build.gradle.kts",
                "plugins { id(\"com.android.library\") version \"8.13.2\" apply(true) }\n",
            ),
            (
                "hosts/bad3/build.gradle.kts",
                "plugins { id(\"com.android.library\") version \"8.13.2\" applyfalse }\n",
            ),
            (
                "hosts/bad4/build.gradle.kts",
                "plugins { id(\"com.android.library\") version \"8.13.2\" my_apply false }\n",
            ),
            (
                "hosts/bad5/build.gradle.kts",
                "plugins { id(\"com.android.library\") version \"8.13.2\" my_apply(false) }\n",
            ),
            (
                "hosts/bad6/build.gradle.kts",
                concat!(
                    "plugins {\n",
                    "    id(\"com.android.library\")\n",
                    "    id(\"org.jetbrains.kotlin.jvm\") version \"2.0.0\" apply false\n",
                    "}\n",
                ),
            ),
        ],
        &[],
        &[],
        &[],
    );
    assert_eq!(
        bad.len(),
        6,
        "apply true, applyfalse, my_apply false, and preceding applied plugin must all fail: {bad:#?}"
    );
}
