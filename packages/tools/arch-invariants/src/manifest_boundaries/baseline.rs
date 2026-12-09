//! Shrink-only approved target allowlists for multi-language `[INV:module-and-host-boundaries]`.
//!
//! All three boundary rules (`packages/** -> hosts/**`, `packages/backends/** -> packages/modules/**`,
//! and library targets in `hosts/**` outside approved thin shells) run at strict zero tolerance with
//! zero legacy baseline tables. These active allowlists are registered as shrink-only in
//! `crate::placement::growth::RATCHET_TABLES`; adding a row requires a `Placement-Growth:` trailer.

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
