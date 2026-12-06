//! Every `nv_policy!` family (`nativeview_abi::policy`) `nv codegen abi` renders for its consumers.
//!
//! Core `nativeview-codegen` stays module-free: it renders [`CORE_POLICIES`] itself
//! (`generate_all_abi_files`), and the module-homed families are registered here, where tools may
//! link pure-spec modules. `nativeview-arch-invariants` derives its
//! `[INV:host-policy-single-source]` manifest and per-consumer read check from [`POLICIES`].

use nativeview_abi::policy::{Policy, CORE_POLICIES};

/// The registered module-homed policy families (`PolicyHome::Module`).
pub const MODULE_POLICIES: &[&Policy] = &[
    &nativeview_image::policy::IMAGE_CACHE_POLICY,
    &nativeview_linking::contract::DEEP_LINK_POLICY,
    &nativeview_app_scene::policy::APP_SCENE_POLICY,
    &nativeview_app_scene::policy::APP_SCENE_SURFACE_POLICY,
    &nativeview_webview::policy::WEBVIEW_POLICY,
    &nativeview_video::policy::VIDEO_POLICY,
    &nativeview_camera::policy::CAMERA_POLICY,
];

/// Every policy family: [`CORE_POLICIES`] then [`MODULE_POLICIES`].
pub const POLICIES: &[&Policy] = &concat::<{ CORE_POLICIES.len() + MODULE_POLICIES.len() }>(CORE_POLICIES, MODULE_POLICIES);

const fn concat<const N: usize>(a: &[&'static Policy], b: &[&'static Policy]) -> [&'static Policy; N] {
    assert!(a.len() + b.len() == N);
    let mut out = [a[0]; N];
    let mut i = 0;
    while i < N {
        out[i] = if i < a.len() { a[i] } else { b[i - a.len()] };
        i += 1;
    }
    out
}
