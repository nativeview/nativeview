//! Shrink-only ratchet baselines for multi-language `[INV:module-and-host-boundaries]` (strict mode).
//!
//! M3b-1..5 and M4-1..4 retired all `PACKAGES_TO_HOSTS_BASELINE`, `HOST_SDK_TARGETS_BASELINE`,
//! and `TRANSITIONAL_BACKEND_MODULE_DEPS` debt; all three tables are permanently locked empty.
//! Adding a row requires a `Placement-Growth:` commit trailer (`crate::placement::growth`); any
//! row whose violation is gone fails immediately as stale so retired debt cannot return.

/// Plan slice tag for synthetic unit tests of multi-language boundary ratchets.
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

/// Strict-mode lock: zero `packages/**` (or shared `cxx/cmake/**`) references into `hosts/**` are
/// permitted after M3b-5. Must remain permanently empty.
pub const PACKAGES_TO_HOSTS_BASELINE: &[BoundaryBaselineRow] = &[];

/// Strict-mode lock: zero reusable host SDK library targets may live in `hosts/**` outside
/// approved thin shells after M3b-5. Must remain permanently empty.
pub const HOST_SDK_TARGETS_BASELINE: &[BoundaryBaselineRow] = &[];

/// Strict-mode lock: M4-1..4 evicted all transitional `PRIVATE` `nv::svg_cxx` / `nv::canvas_cxx`
/// backend links. Must remain permanently empty.
pub const TRANSITIONAL_BACKEND_MODULE_DEPS: &[BoundaryBaselineRow] = &[];

/// Approved thin-shell CMake library targets in `hosts/**` (JNI entrypoint & RN-Windows bridge).
pub const APPROVED_HOST_CMAKE_TARGETS: &[(&str, &str)] = &[
    ("hosts/android-shell/CMakeLists.txt", "nv_android_shell"),
    ("hosts/windows-shell/CMakeLists.txt", "nv_rnw_component"),
];

/// Approved thin host-kit autolinking wrapper targets in `hosts/{rn-kit,nitro-ui-kit}` (re-exporting
/// `packages/backends/*` & `packages/core/host-*` with zero capability logic in `hosts/`).
pub const APPROVED_HOST_KIT_TARGETS: &[(&str, &str)] = &[
    ("hosts/nitro-ui-kit/Package.swift", "NativeViewAppleHost"),
    ("hosts/nitro-ui-kit/Package.swift", "NativeViewHost"),
    ("hosts/rn-kit/android/build.gradle", "com.android.library"),
];

/// Core CMake `nv::*` targets that backends are always allowed to link.
pub const CORE_CMAKE_NV_TARGETS: &[&str] = &[
    "nv::host_cxx",
    "nv::runtime",
    "nv::host_test_support",
];

/// Only these module targets may ever appear in [`TRANSITIONAL_BACKEND_MODULE_DEPS`] (and only
/// with `PRIVATE` visibility in CMake) until M4-4 evicts `svg` and `canvas`.
pub const TRANSITIONAL_ALLOWED_TARGETS: &[&str] = &[
    "nv::svg_cxx",
    "nv::canvas_cxx",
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
        assert!(
            TRANSITIONAL_BACKEND_MODULE_DEPS.is_empty(),
            "M4-1..4 retired all transitional CMake backend->module deps; TRANSITIONAL_BACKEND_MODULE_DEPS must stay empty: {TRANSITIONAL_BACKEND_MODULE_DEPS:?}"
        );
    }
}
