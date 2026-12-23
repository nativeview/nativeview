//! Loadable per-module `cdylib` and `wasm32` Direct-FFI exports for `nativeview-lottie`.
//!
//! Built via `cargo xtask module build lottie` (sets `NV_BUILD_RUST_MODULE=1` + `--features cdylib`).

use crate::direct::DirectLottieEngine;

export_lottie_direct!(DirectLottieEngine, crate::spec);

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[cfg(not(target_arch = "wasm32"))]
mod native_runtime {
    use nativeview_abi::RustServiceHandle;

    use crate::runtime_service::lottie_runtime_service;

    fn build_runtime_handle() -> RustServiceHandle {
        lottie_runtime_service()
    }

    nativeview_abi::export_rust_module_runtime!(
        register = nv_mod_lottie_register_runtime,
        unregister = nv_mod_lottie_unregister_runtime,
        reregister = nv_mod_lottie_reregister_runtime,
        factory = build_runtime_handle,
    );
}
