//! Shrink-only ratchet baselines for multi-language `[INV:module-and-host-boundaries]`.
//!
//! Every row captures a known pre-M3b violation annotated with the M3b/M4 sub-slice that retires
//! it. Adding a row requires a `Placement-Growth:` commit trailer (`crate::placement::growth`);
//! any row whose violation is gone fails immediately as stale so retired debt cannot return.

/// Plan slice that retires a multi-language boundary ratchet entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BoundarySlice {
    /// Apple + SwiftUI backend extraction (`packages/backends/{apple,swiftui}` + `packs/standard-swift`).
    M3b1,
    /// Android + Compose backend extraction (`packages/backends/{android,compose}` + `packs/standard-android`).
    M3b2,
    /// Flutter backend extraction (`packages/backends/flutter` + `packs/standard-flutter`).
    M3b3,
    /// Qt, GTK, Windows backend extraction (`packages/backends/{qt,gtk,windows}`).
    M3b4,
    /// Rust desktop & web backend extraction (`packages/backends/{skia-desktop,web-runtime}`).
    M3b5,
    /// Apple + SwiftUI `svg`/`canvas` eviction (`packages/modules/{svg,canvas}/{apple,swiftui}`).
    M4_1,
    /// Qt, GTK, Windows `svg`/`canvas` eviction (`packages/modules/{svg,canvas}/{qt,gtk,windows}`).
    M4_4,
}

impl BoundarySlice {
    pub const fn label(self) -> &'static str {
        match self {
            Self::M3b1 => "M3b-1",
            Self::M3b2 => "M3b-2",
            Self::M3b3 => "M3b-3",
            Self::M3b4 => "M3b-4",
            Self::M3b5 => "M3b-5",
            Self::M4_1 => "M4-1",
            Self::M4_4 => "M4-4",
        }
    }
}

/// One ratcheted boundary violation keyed on `(manifest, target)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundaryBaselineRow {
    pub manifest: &'static str,
    pub target: &'static str,
    pub retired_by: BoundarySlice,
    pub why: &'static str,
}

const fn row(
    manifest: &'static str,
    target: &'static str,
    retired_by: BoundarySlice,
    why: &'static str,
) -> BoundaryBaselineRow {
    BoundaryBaselineRow { manifest, target, retired_by, why }
}

/// Pre-M3b `packages/**` (and shared `cxx/cmake/**`) references back into `hosts/**`.
/// Shrink-only; must reach empty by M3b-5.
pub const PACKAGES_TO_HOSTS_BASELINE: &[BoundaryBaselineRow] = &[
    row(
        "cxx/cmake/NveModuleCxx.cmake",
        "hosts/apple-common",
        BoundarySlice::M3b1,
        "nve_define_apple_view_module includes hosts/apple-common until M3b-1 moves it to packages/backends/apple",
    ),
    row(
        "packages/modules/camera/apple/CMakeLists.txt",
        "hosts/apple-common",
        BoundarySlice::M3b1,
        "camera Apple CMake test compiles hosts/apple-common bridge until M3b-1 extracts packages/backends/apple",
    ),
    row(
        "packages/modules/camera/android/build.gradle.kts",
        "dev.nve:compose-kit",
        BoundarySlice::M3b2,
        "camera Android Gradle depends on compose-kit until M3b-2 extracts packages/backends/compose",
    ),
    row(
        "packages/modules/camera/flutter/pubspec.yaml",
        "hosts/flutter-plugin",
        BoundarySlice::M3b3,
        "camera Flutter plugin path-depends on hosts/flutter-plugin until M3b-3 extracts packages/backends/flutter",
    ),
];

/// Pre-M3b reusable host SDK library targets living in `hosts/**` prior to M3b-1..4 extraction.
/// Shrink-only; must reach empty by M3b-5.
pub const HOST_SDK_TARGETS_BASELINE: &[BoundaryBaselineRow] = &[
    row(
        "hosts/apple-common/Package.swift",
        "NveAppleCore",
        BoundarySlice::M3b1,
        "Apple Core ObjC library moves to packages/backends/apple in M3b-1",
    ),
    row(
        "hosts/swiftui-kit/Package.swift",
        "NveSwiftUI",
        BoundarySlice::M3b1,
        "SwiftUI toolkit library moves to packages/backends/swiftui and packs/standard-swift in M3b-1",
    ),
    row(
        "hosts/ios-shell/CMakeLists.txt",
        "nve_ios_shell_lib",
        BoundarySlice::M3b1,
        "UIKit surface view library extracts into packages/backends/apple in M3b-1",
    ),
    row(
        "hosts/macos-shell/CMakeLists.txt",
        "nve_macos_shell_lib",
        BoundarySlice::M3b1,
        "AppKit surface view library extracts into packages/backends/apple in M3b-1",
    ),
    row(
        "hosts/compose-kit/build.gradle.kts",
        "com.android.library",
        BoundarySlice::M3b2,
        "Compose Android library moves to packages/backends/compose and packs/standard-android in M3b-2",
    ),
    row(
        "hosts/flutter-plugin/pubspec.yaml",
        "nve_flutter",
        BoundarySlice::M3b3,
        "Flutter toolkit plugin moves to packages/backends/flutter and packs/standard-flutter in M3b-3",
    ),
    row(
        "hosts/gtk-shell/CMakeLists.txt",
        "nve_gtk_shell_lib",
        BoundarySlice::M3b4,
        "GTK4 backend library extracts to packages/backends/gtk in M3b-4",
    ),
    row(
        "hosts/qt-shell/CMakeLists.txt",
        "nve_qt_shell_lib",
        BoundarySlice::M3b4,
        "Qt Widgets backend library extracts to packages/backends/qt in M3b-4",
    ),
    row(
        "hosts/qt-shell/CMakeLists.txt",
        "nve_qt_quick_lib",
        BoundarySlice::M3b4,
        "Qt Quick backend library extracts to packages/backends/qt in M3b-4",
    ),
    row(
        "hosts/windows-shell/CMakeLists.txt",
        "nve_windows_shell_lib",
        BoundarySlice::M3b4,
        "Win32 and Direct2D backend library extracts to packages/backends/windows in M3b-4",
    ),
];

/// Transitional M3b `PRIVATE` `nve::svg_cxx` / `nve::canvas_cxx` links permitted in extracted CMake
/// backends (`packages/backends/{apple,qt,gtk,windows}/CMakeLists.txt`) strictly between M3b and
/// M4 eviction. `PUBLIC` / `INTERFACE` links and any other module target are always rejected.
pub const TRANSITIONAL_BACKEND_MODULE_DEPS: &[BoundaryBaselineRow] = &[];

/// Approved thin-shell CMake library targets in `hosts/**` (JNI entrypoint & RN-Windows bridge).
pub const APPROVED_HOST_CMAKE_TARGETS: &[(&str, &str)] = &[
    ("hosts/android-shell/CMakeLists.txt", "nve_android_shell"),
    ("hosts/windows-shell/CMakeLists.txt", "nve_rnw_component"),
];

/// Core CMake `nve::*` targets that backends are always allowed to link.
pub const CORE_CMAKE_NVE_TARGETS: &[&str] = &[
    "nve::host_cxx",
    "nve::runtime",
    "nve::host_test_support",
];

/// Only these module targets may ever appear in [`TRANSITIONAL_BACKEND_MODULE_DEPS`] (and only
/// with `PRIVATE` visibility in CMake) until M4 evicts `svg` and `canvas`.
pub const TRANSITIONAL_ALLOWED_TARGETS: &[&str] = &[
    "nve::svg_cxx",
    "nve::canvas_cxx",
];
