//! Single-source cross-host default toggle capsule geometry (`TOGGLE_POLICY`).
//!
//! Regenerated into C/C++/ObjC++ via `nv codegen abi` (`[INV:host-policy-single-source]`).

use nativeview_abi::policy::{PolicyConsumer, PolicyHome, PolicyLang};

nativeview_abi::nv_policy! {
    /// Default capsule geometry for standalone `nv.toggle` switch controls.
    pub policy TOGGLE_POLICY = "toggle" in PolicyHome::Module("toggle"), consumers [
        PolicyConsumer {
            lang: PolicyLang::C,
            path: "packages/modules/toggle/",
        },
    ];
    /// Default switch capsule track width in logical px.
    pub const TOGGLE_CAPSULE_WIDTH_PX: u16 = 44;
    /// Default switch capsule track height in logical px.
    pub const TOGGLE_CAPSULE_HEIGHT_PX: u16 = 24;
}

/// Default switch capsule track width in logical px (`44px`).
#[inline]
pub const fn toggle_capsule_width() -> f32 {
    TOGGLE_CAPSULE_WIDTH_PX as f32
}

/// Default switch capsule track height in logical px (`24px`).
#[inline]
pub const fn toggle_capsule_height() -> f32 {
    TOGGLE_CAPSULE_HEIGHT_PX as f32
}
