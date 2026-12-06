//! Every `nv_policy!` family (`nativeview_abi::policy`) `nv codegen abi` renders for its consumers.
//!
//! Core `nativeview-codegen` stays module-free, so the registry lives here, where tools may link
//! pure-spec modules. `nativeview-arch-invariants` derives its `[INV:host-policy-single-source]`
//! manifest and per-consumer read check from the same list.

use nativeview_abi::policy::{Policy, PolicyHome};

/// The registered policy families.
pub const POLICIES: &[&Policy] = &[
    &nativeview_abi::runtime::GESTURE_POLICY,
    &nativeview_image::policy::IMAGE_CACHE_POLICY,
    &nativeview_linking::contract::DEEP_LINK_POLICY,
    &nativeview_app_scene::policy::APP_SCENE_POLICY,
    &nativeview_app_scene::policy::APP_SCENE_SURFACE_POLICY,
    &nativeview_webview::policy::WEBVIEW_POLICY,
    &nativeview_video::policy::VIDEO_POLICY,
    &nativeview_camera::policy::CAMERA_POLICY,
    &nativeview_native_component::policy::NATIVE_COMPONENT_POLICY,
];

/// The registered families `nv codegen abi` renders beyond the core ABI files: the module-homed
/// ones (core-homed families ride with `generate_all_abi_files`).
pub fn module_policies() -> Vec<&'static Policy> {
    POLICIES.iter().copied().filter(|p| !matches!(p.home, PolicyHome::Core)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A core-homed family missing from `CORE_POLICIES` would never be generated.
    #[test]
    fn core_policies_are_exactly_the_core_homed_registry_entries() {
        let core: Vec<_> = POLICIES.iter().filter(|p| matches!(p.home, PolicyHome::Core)).map(|p| p.family).collect();
        let listed: Vec<_> = nativeview_abi::runtime::CORE_POLICIES.iter().map(|p| p.family).collect();
        assert_eq!(core, listed);
    }
}
