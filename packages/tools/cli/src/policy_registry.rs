//! Every `nve_policy!` family (`nve_abi::policy`) `nve codegen abi` renders for its consumers.
//!
//! Core `nve-codegen` stays module-free, so the registry lives here, where tools may link
//! pure-spec modules. `nve-arch-invariants` derives its `[INV:host-policy-single-source]`
//! manifest and per-consumer read check from the same list.

use nve_abi::policy::Policy;

/// The registered policy families.
pub const POLICIES: &[&Policy] = &[
    &nve_image::policy::IMAGE_CACHE_POLICY,
    &nve_linking::contract::DEEP_LINK_POLICY,
    &nve_app_scene::policy::APP_SCENE_POLICY,
    &nve_app_scene::policy::APP_SCENE_SURFACE_POLICY,
    &nve_webview::policy::WEBVIEW_POLICY,
    &nve_video::policy::VIDEO_POLICY,
    &nve_camera::policy::CAMERA_POLICY,
];
