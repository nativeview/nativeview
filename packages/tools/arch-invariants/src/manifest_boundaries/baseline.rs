//! Shrink-only ratchet baselines for multi-language `[INV:module-and-host-boundaries]` (strict mode).
//!
//! M3b-1..5 retired all `PACKAGES_TO_HOSTS_BASELINE` and `HOST_SDK_TARGETS_BASELINE` debt; both
//! tables are permanently locked empty. Only the remaining M4-4 transitional `PRIVATE` CMake
//! `svg_cxx` / `canvas_cxx` links remain in [`TRANSITIONAL_BACKEND_MODULE_DEPS`]. Adding a row
//! requires a `Placement-Growth:` commit trailer (`crate::placement::growth`); any row whose
//! violation is gone fails immediately as stale so retired debt cannot return.

/// Plan slice that retires a remaining multi-language boundary ratchet entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BoundarySlice {
    /// Qt, GTK, Windows `svg`/`canvas` eviction (`packages/modules/{svg,canvas}/{qt,gtk,windows}`).
    M4_4,
}

impl BoundarySlice {
    pub const fn label(self) -> &'static str {
        match self {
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

/// Strict-mode lock: zero `packages/**` (or shared `cxx/cmake/**`) references into `hosts/**` are
/// permitted after M3b-5. Must remain permanently empty.
pub const PACKAGES_TO_HOSTS_BASELINE: &[BoundaryBaselineRow] = &[];

/// Strict-mode lock: zero reusable host SDK library targets may live in `hosts/**` outside
/// approved thin shells after M3b-5. Must remain permanently empty.
pub const HOST_SDK_TARGETS_BASELINE: &[BoundaryBaselineRow] = &[];

/// Transitional `PRIVATE` `nve::svg_cxx` / `nve::canvas_cxx` links permitted in extracted CMake
/// backends (`packages/backends/{qt,gtk,windows}/CMakeLists.txt`) strictly until M4-4 eviction.
/// `PUBLIC` / `INTERFACE` links and any other module target are always rejected.
pub const TRANSITIONAL_BACKEND_MODULE_DEPS: &[BoundaryBaselineRow] = &[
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
/// with `PRIVATE` visibility in CMake) until M4-4 evicts `svg` and `canvas`.
pub const TRANSITIONAL_ALLOWED_TARGETS: &[&str] = &[
    "nve::svg_cxx",
    "nve::canvas_cxx",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_mode_baselines_are_permanently_empty() {
        assert!(
            PACKAGES_TO_HOSTS_BASELINE.is_empty(),
            "M3b-1..5 retired all packages/** -> hosts/** debt; PACKAGES_TO_HOSTS_BASELINE must stay empty: {PACKAGES_TO_HOSTS_BASELINE:?}"
        );
        assert!(
            HOST_SDK_TARGETS_BASELINE.is_empty(),
            "M3b-1..5 retired all host SDK library targets; HOST_SDK_TARGETS_BASELINE must stay empty: {HOST_SDK_TARGETS_BASELINE:?}"
        );
        for entry in TRANSITIONAL_BACKEND_MODULE_DEPS {
            assert_eq!(
                entry.retired_by,
                BoundarySlice::M4_4,
                "only M4-4 transitional CMake backend->module deps may remain: {entry:?}"
            );
            assert!(
                TRANSITIONAL_ALLOWED_TARGETS.contains(&entry.target),
                "unexpected transitional target: {entry:?}"
            );
        }
    }
}
