//! Loadable per-module `cdylib` and `wasm32` Direct-FFI exports for `nativeview-router`.

use crate::direct::DirectRouterEngine;

export_router_direct!(DirectRouterEngine, crate::spec);

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[cfg(not(target_arch = "wasm32"))]
mod native_runtime {
    use nativeview_abi::RustServiceHandle;

    use crate::runtime_service::router_runtime_service;

    fn build_runtime_handle() -> RustServiceHandle {
        router_runtime_service()
    }

    nativeview_abi::export_rust_module_runtime!(
        register = nv_mod_router_register_runtime,
        unregister = nv_mod_router_unregister_runtime,
        reregister = nv_mod_router_reregister_runtime,
        factory = build_runtime_handle,
    );
}
