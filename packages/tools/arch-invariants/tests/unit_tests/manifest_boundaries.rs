//! Unit and mutation tests for multi-language `[INV:module-and-host-boundaries]`
//! (`manifest_boundaries`).

use nve_arch_invariants::manifest_boundaries::baseline::{BoundaryBaselineRow, BoundarySlice};
use nve_arch_invariants::manifest_boundaries::check_manifest_boundaries;
use nve_arch_invariants::Violation;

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
                "[package]\nname = \"nve-a11y\"\ndescription = \"Bridge for hosts/windows-shell\"\n",
            ),
            (
                "packages/modules/camera/flutter/pubspec.yaml",
                "name: nve_camera_flutter\ndescription: >-\n  Uses hosts/flutter-plugin hook.\ndependencies:\n  nve_flutter:\n    path: ../../../backends/flutter\n",
            ),
            (
                "packages/modules/blur/Package.swift",
                "// hosts/apple-common in comment only\nlet package = Package(dependencies: [.package(path: \"../../backends/apple\")])\n",
            ),
            (
                "packages/modules/camera/apple/CMakeLists.txt",
                "# ${NVE_REPO_ROOT}/hosts/apple-common in comment only\nadd_library(nve_cam STATIC cam.mm)\n",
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
                "dependencies { compileOnly(\"dev.nve:compose-kit\") }\n",
            ),
            (
                "packages/modules/foo/flutter/pubspec.yaml",
                "name: foo\ndependencies:\n  nve_flutter:\n    path: ../../../../hosts/flutter-plugin\n",
            ),
            (
                "packages/modules/foo/apple/CMakeLists.txt",
                "set(DIR \"${NVE_REPO_ROOT}/hosts/apple-common\")\n",
            ),
            (
                "cxx/cmake/NveModuleCxx.cmake",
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
        BoundarySlice::M3b3,
    )];
    let ok = run(
        &[(
            "packages/modules/foo/flutter/pubspec.yaml",
            "name: foo\ndependencies:\n  nve_flutter:\n    path: ../../../../hosts/flutter-plugin\n",
        )],
        &baseline,
        &[],
        &[],
    );
    assert!(ok.is_empty(), "{ok:?}");

    let stale = run(
        &[(
            "packages/modules/foo/flutter/pubspec.yaml",
            "name: foo\ndependencies:\n  nve_flutter:\n    path: ../../../backends/flutter\n",
        )],
        &baseline,
        &[],
        &[],
    );
    assert!(
        stale.iter().any(|v| v.reason.contains("stale PACKAGES_TO_HOSTS_BASELINE") && v.reason.contains("M3b-3")),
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
                "[dependencies]\nnve-svg = { path = \"../../modules/svg\" }\n",
            ),
            (
                "packages/backends/swiftui/Package.swift",
                "let package = Package(dependencies: [.package(path: \"../../modules/clipboard\")])\n",
            ),
            (
                "packages/backends/compose/build.gradle.kts",
                "val m = nveRepoRoot.resolve(\"packages/modules/linking/android\")\n",
            ),
            (
                "packages/backends/flutter/pubspec.yaml",
                "name: nve_flutter\ndependencies:\n  nve_clipboard:\n    path: ../../modules/clipboard/dart\n",
            ),
            (
                "packages/backends/qt/CMakeLists.txt",
                "target_link_libraries(nve_backend_qt PRIVATE nve::host_cxx nve::runtime nve::camera_qt)\nnve_link_qt_os_modules(nve_backend_qt)\n",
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
        "target_link_libraries(nve_backend_apple\n  PUBLIC nve::host_cxx nve::runtime\n  PRIVATE nve::svg_cxx nve::canvas_cxx)\ntarget_link_libraries(nve_backend_apple_test PRIVATE nve::svg_cxx_fixture)\n",
    );
    let unbaselined = run(&[private_cmake], &[], &[], &[]);
    assert_eq!(unbaselined.len(), 2, "unlisted PRIVATE svg/canvas must fail: {unbaselined:?}");

    let trans = [
        b_row("packages/backends/apple/CMakeLists.txt", "nve::svg_cxx", BoundarySlice::M4_1),
        b_row("packages/backends/apple/CMakeLists.txt", "nve::canvas_cxx", BoundarySlice::M4_1),
    ];
    let allowed = run(&[private_cmake], &[], &[], &trans);
    assert!(allowed.is_empty(), "listed PRIVATE svg/canvas + test fixture must pass: {allowed:?}");

    let public_cmake = (
        "packages/backends/apple/CMakeLists.txt",
        "target_link_libraries(nve_backend_apple PUBLIC nve::svg_cxx PRIVATE nve::canvas_cxx)\n",
    );
    let public_v = run(&[public_cmake], &[], &[], &trans);
    assert!(
        public_v.iter().any(|v| v.reason.contains("must be `PRIVATE`")),
        "PUBLIC transitional svg_cxx must fail even if allowlisted: {public_v:?}"
    );

    let stale = run(
        &[(
            "packages/backends/apple/CMakeLists.txt",
            "target_link_libraries(nve_backend_apple PUBLIC nve::host_cxx nve::runtime)\n",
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
    let bad_trans = [b_row("packages/backends/apple/CMakeLists.txt", "nve::camera_apple", BoundarySlice::M4_1)];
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
            ("hosts/skia-shell/Cargo.toml", "[package]\nname = \"nve-skia-shell\"\n[[bin]]\nname = \"nve-skia-shell\"\n"),
            ("hosts/web-shell/Cargo.toml", "[package]\nname = \"nve-web-shell\"\n[lib]\ncrate-type = [\"rlib\"]\n"),
            (
                "hosts/android-shell/CMakeLists.txt",
                "add_library(nve_android_shell SHARED jni.cpp)\nadd_library(nve_mock_app MODULE tests/mock.cpp)\n",
            ),
            (
                "hosts/windows-shell/CMakeLists.txt",
                "add_library(nve_accessibility_windows SHARED IMPORTED GLOBAL)\nadd_library(nve_rnw_component STATIC NveRnwComponentView.cpp)\nadd_executable(nve_windows_shell main.cpp)\n",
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
            ("hosts/new-sdk/Cargo.toml", "[package]\nname = \"nve-new-sdk\"\n"),
            ("hosts/new-swift/Package.swift", "let p = Package(products: [.library(name: \"NewSwift\", targets: [\"NewSwift\"])])\n"),
            ("hosts/new-android/build.gradle.kts", "plugins { id(\"com.android.library\") }\n"),
            ("hosts/new-flutter/pubspec.yaml", "name: nve_new_flutter\nflutter:\n  plugin:\n    platforms:\n      ios:\n        pluginClass: Foo\n"),
            ("hosts/new-qt/CMakeLists.txt", "add_library(nve_new_qt_lib STATIC foo.cpp)\n"),
        ],
        &[],
        &[],
        &[],
    );
    assert_eq!(bad.len(), 5, "all 5 host SDK library target kinds must fail: {bad:?}");

    // Baselining a host SDK target passes; deleting it makes the baseline row stale.
    let baseline = [b_row("hosts/new-swift/Package.swift", "NewSwift", BoundarySlice::M3b1)];
    let ok = run(
        &[("hosts/new-swift/Package.swift", "let p = Package(products: [.library(name: \"NewSwift\", targets: [\"NewSwift\"])])\n")],
        &[],
        &baseline,
        &[],
    );
    assert!(ok.is_empty(), "{ok:?}");

    let stale = run(&[], &[], &baseline, &[]);
    assert!(
        stale.iter().any(|v| v.reason.contains("stale HOST_SDK_TARGETS_BASELINE") && v.reason.contains("M3b-1")),
        "deleted host SDK must fail as stale: {stale:?}"
    );
}
