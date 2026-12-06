//! Browser leaf of `nativeview-haptics` (`NV_MOD_HAPTICS_SERVICE_ID`):
//! - Generated `export_haptics_web_host!` binding (ADR-018) over `js/host.js`, which plays every
//!   impact, notification, selection, and interaction style as a single-sourced PWM
//!   `navigator.vibrate` pattern (`nv_haptics_web_policy.generated.js`).
//! - [`HapticWebSystem`] (`WebTableSystem`): lazy, bounded-pool iOS Safari `<input type="checkbox"
//!   switch>` decoration overlay for trusted-tap haptics on iOS 17.4+/26.5+.
//!
//! [`WebHaptics`] is `WebHapticsHost` on `wasm32` and the shared in-memory
//! [`nativeview_haptics::MemoryHaptics`] elsewhere (native tests of web hosts). Both implement the
//! generated `HapticsBackend`, so hosts box it with `box_haptics_host_ops` and slot it as
//! `dyn HapticsBackend` directly.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod overlay;

pub use overlay::{
    has_interactive_descendant, is_excluded_haptic_host_tag, is_node_layout_static,
    is_overlay_eligible, HapticWebSystem, HAPTIC_DECORATION_TAG, HAPTIC_OVERLAY_POOL_CAP,
};

nativeview_haptics::export_haptics_web_host!(
    nativeview_haptics::spec,
    "/js/host.js",
    files = ["/js/nv_haptics_web_policy.generated.js"]
);

// Hand-written target alias; delete once the generator emits it with the binding.
/// The browser haptics backend of this target.
#[cfg(target_arch = "wasm32")]
pub type WebHaptics = WebHapticsHost;
/// The browser haptics backend of this target.
#[cfg(not(target_arch = "wasm32"))]
pub type WebHaptics = nativeview_haptics::MemoryHaptics;
