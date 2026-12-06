//! Every `nv_policy!` family (`nativeview_abi::policy`) `nv codegen abi` renders for its consumers.
//!
//! Core `nativeview-codegen` stays module-free, so the registry lives here, where tools may link
//! pure-spec modules. `nativeview-arch-invariants` derives its `[INV:host-policy-single-source]`
//! manifest and per-consumer read check from the same list.

use nativeview_abi::policy::Policy;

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
];
