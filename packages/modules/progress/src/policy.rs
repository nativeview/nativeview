//! Single-source cross-host default progress bar geometry (`PROGRESS_POLICY`).
//!
//! Regenerated into C/C++/ObjC++ via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Default linear geometry for standalone `nv.progress` controls.
    pub policy PROGRESS_POLICY = "progress" in PolicyHome::Module("progress"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/progress/",
        },
        PolicyConsumer {
            lang: PolicyLang::Swift,
            path: "packages/modules/progress/apple/Sources/NativeViewProgressApple/",
        },
        PolicyConsumer {
            lang: PolicyLang::Dart,
            path: "packages/modules/progress/dart/lib/",
        },
    ];
    /// Default standalone linear progress bar width in logical px.
    pub const PROGRESS_DEFAULT_WIDTH_PX: u16 = 120;
    /// Default standalone linear progress bar height in logical px.
    pub const PROGRESS_DEFAULT_HEIGHT_PX: u16 = 8;
}

/// Default standalone linear progress bar width in logical px (`120px`).
#[inline]
pub const fn progress_default_width() -> f32 {
    PROGRESS_DEFAULT_WIDTH_PX as f32
}

/// Default standalone linear progress bar height in logical px (`8px`).
#[inline]
pub const fn progress_default_height() -> f32 {
    PROGRESS_DEFAULT_HEIGHT_PX as f32
}
