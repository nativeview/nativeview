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
pub const PACKAGES_TO_HOSTS_BASELINE: &[BoundaryBaselineRow] = &[];

/// Pre-M3b reusable host SDK library targets living in `hosts/**` prior to M3b-1..4 extraction.
/// Shrink-only; must reach empty by M3b-5.
pub const HOST_SDK_TARGETS_BASELINE: &[BoundaryBaselineRow] = &[];

/// Transitional M3b `PRIVATE` `nve::svg_cxx` / `nve::canvas_cxx` links permitted in extracted CMake
/// backends (`packages/backends/{apple,qt,gtk,windows}/CMakeLists.txt`) strictly between M3b and
/// M4 eviction. `PUBLIC` / `INTERFACE` links and any other module target are always rejected.
pub const TRANSITIONAL_BACKEND_MODULE_DEPS: &[BoundaryBaselineRow] = &[
    row(
        "packages/backends/apple/CMakeLists.txt",
        "nve::canvas_cxx",
        BoundarySlice::M4_1,
        "NveAppleCanvasView and NveAppleSceneReconciler link nve::canvas_cxx privately until M4-1 evicts canvas",
    ),
    row(
        "packages/backends/apple/CMakeLists.txt",
        "nve::svg_cxx",
        BoundarySlice::M4_1,
        "NveAppleSvgView and NveAppleSceneReconciler link nve::svg_cxx privately until M4-1 evicts svg",
    ),
    row(
        "packages/backends/gtk/CMakeLists.txt",
        "nve::canvas_cxx",
        BoundarySlice::M4_4,
        "NveGtkMedia and NveGtkReconciler link nve::canvas_cxx privately until M4-4 evicts canvas",
    ),
    row(
        "packages/backends/gtk/CMakeLists.txt",
        "nve::svg_cxx",
        BoundarySlice::M4_4,
        "NveGtkSvg and NveGtkReconciler link nve::svg_cxx privately until M4-4 evicts svg",
    ),
    row(
        "packages/backends/qt/CMakeLists.txt",
        "nve::canvas_cxx",
        BoundarySlice::M4_4,
        "NveQtDrawList and NveQtPaint link nve::canvas_cxx privately until M4-4 evicts canvas",
    ),
    row(
        "packages/backends/qt/CMakeLists.txt",
        "nve::svg_cxx",
        BoundarySlice::M4_4,
        "NveQtSvg and NveQtPaint link nve::svg_cxx privately until M4-4 evicts svg",
    ),
    row(
        "packages/backends/windows/CMakeLists.txt",
        "nve::canvas_cxx",
        BoundarySlice::M4_4,
        "NveWinD2DMedia and NveWinVisualTree link nve::canvas_cxx privately until M4-4 evicts canvas",
    ),
    row(
        "packages/backends/windows/CMakeLists.txt",
        "nve::svg_cxx",
        BoundarySlice::M4_4,
        "NveWinD2DSvg and NveWinVisualTree link nve::svg_cxx privately until M4-4 evicts svg",
    ),
];

/// Approved thin-shell CMake library targets in `hosts/**` (JNI entrypoint & RN-Windows bridge).
pub const APPROVED_HOST_CMAKE_TARGETS: &[(&str, &str)] = &[
    ("hosts/android-shell/CMakeLists.txt", "nve_android_shell"),
    ("hosts/windows-shell/CMakeLists.txt", "nve_rnw_component"),
];

/// Approved thin host-kit autolinking wrapper targets in `hosts/{rn-kit,nitro-ui-kit}` (re-exporting
/// `packages/backends/*` & `packages/core/host-*` with zero capability logic in `hosts/`).
pub const APPROVED_HOST_KIT_TARGETS: &[(&str, &str)] = &[
    ("hosts/nitro-ui-kit/Package.swift", "NveAppleHost"),
    ("hosts/nitro-ui-kit/Package.swift", "NveHost"),
    ("hosts/rn-kit/android/build.gradle", "com.android.library"),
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
