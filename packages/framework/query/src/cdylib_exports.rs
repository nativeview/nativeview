//! Loadable per-module `cdylib` and `wasm32` Direct-FFI exports for `nativeview-query`.

use crate::direct::DirectQueryEngine;

export_query_direct!(DirectQueryEngine, crate::spec);

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[cfg(not(target_arch = "wasm32"))]
mod native_runtime {
    use nativeview_abi::RustServiceHandle;

    use crate::runtime_service::query_runtime_service;

    fn build_runtime_handle() -> RustServiceHandle {
        query_runtime_service()
    }

    nativeview_abi::export_rust_module_runtime!(
        register = nv_mod_query_register_runtime,
        unregister = nv_mod_query_unregister_runtime,
        reregister = nv_mod_query_reregister_runtime,
        factory = build_runtime_handle,
    );
}
