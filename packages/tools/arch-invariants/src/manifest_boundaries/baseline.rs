//! Shrink-only ratchet baselines for multi-language `[INV:module-and-host-boundaries]` (strict mode).
//!
//! All `PACKAGES_TO_HOSTS_BASELINE`, `HOST_SDK_TARGETS_BASELINE`,
//! `TRANSITIONAL_BACKEND_MODULE_DEPS`, and `TRANSITIONAL_ALLOWED_TARGETS` debt is retired; all
//! four tables are permanently locked empty. Adding a row requires a `Placement-Growth:` commit
//! trailer (`crate::placement::growth`); any row whose violation is gone fails immediately as
//! stale so retired debt cannot return.

/// One ratcheted boundary violation keyed on `(manifest, target)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoundaryBaselineRow {
    pub manifest: &'static str,
    pub target: &'static str,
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

/// Strict-mode lock: zero transitional CMake module targets are permitted in
/// [`TRANSITIONAL_BACKEND_MODULE_DEPS`]. Must remain permanently empty.
pub const TRANSITIONAL_ALLOWED_TARGETS: &[&str] = &[];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_mode_baselines_are_permanently_empty() {
        assert!(
            PACKAGES_TO_HOSTS_BASELINE.is_empty(),
            "PACKAGES_TO_HOSTS_BASELINE must stay empty: {PACKAGES_TO_HOSTS_BASELINE:?}"
        );
        assert!(
            HOST_SDK_TARGETS_BASELINE.is_empty(),
            "HOST_SDK_TARGETS_BASELINE must stay empty: {HOST_SDK_TARGETS_BASELINE:?}"
        );
        assert!(
            TRANSITIONAL_BACKEND_MODULE_DEPS.is_empty(),
            "TRANSITIONAL_BACKEND_MODULE_DEPS must stay empty: {TRANSITIONAL_BACKEND_MODULE_DEPS:?}"
        );
        assert!(
            TRANSITIONAL_ALLOWED_TARGETS.is_empty(),
            "TRANSITIONAL_ALLOWED_TARGETS must stay empty: {TRANSITIONAL_ALLOWED_TARGETS:?}"
        );
    }
}
