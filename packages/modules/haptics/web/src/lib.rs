//! Browser leaf of `nativeview-haptics` (`NV_MOD_HAPTICS_SERVICE_ID`): the generated
//! `export_haptics_web_host!` binding (ADR-018) over `js/host.js`, which plays every impact,
//! notification and selection style as a `navigator.vibrate` pattern.
//!
//! [`WebHaptics`] is `WebHapticsHost` on `wasm32` and the shared in-memory
//! [`nativeview_haptics::MemoryHaptics`] elsewhere (native tests of web hosts). Both implement the
//! generated `HapticsBackend`, so hosts box it with `box_haptics_host_ops` and slot it as
//! `dyn HapticsBackend` directly.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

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
