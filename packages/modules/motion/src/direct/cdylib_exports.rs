//! Loadable per-module `cdylib` and `wasm32` Direct-FFI exports for `nativeview-motion`.
//!
//! Built via `cargo xtask module build motion` (sets `NV_BUILD_RUST_MODULE=1` + `--features cdylib`).
//! On native targets, links dynamically against the shared `libnv_runtime` and auto-registers the
//! `Motion` service on `libnv_runtime`'s router at library load time via
//! [`nativeview_abi::export_rust_module_runtime!`].

use super::DirectMotionEngine;

export_motion_direct!(DirectMotionEngine, crate::spec);

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[cfg(not(target_arch = "wasm32"))]
mod native_runtime {
    use nativeview_abi::RustServiceHandle;

    use super::super::runtime_service::motion_runtime_service;

    fn build_runtime_handle() -> RustServiceHandle {
        motion_runtime_service()
    }

    nativeview_abi::export_rust_module_runtime!(
        register = nv_mod_motion_register_runtime,
        unregister = nv_mod_motion_unregister_runtime,
        reregister = nv_mod_motion_reregister_runtime,
        factory = build_runtime_handle,
    );
}
