//! Loadable per-module `cdylib` and `wasm32` Direct-FFI exports for `nativeview-svg`.
//!
//! Built via `cargo xtask module build svg` (sets `NV_BUILD_RUST_MODULE=1` + `--features cdylib`).

use crate::direct::DirectSvgEngine;

export_svg_direct!(DirectSvgEngine, crate::spec);

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[cfg(not(target_arch = "wasm32"))]
mod native_runtime {
    use nativeview_abi::RustServiceHandle;

    use crate::runtime_service::svg_runtime_service;

    fn build_runtime_handle() -> RustServiceHandle {
        svg_runtime_service()
    }

    nativeview_abi::export_rust_module_runtime!(
        register = nv_mod_svg_register_runtime,
        unregister = nv_mod_svg_unregister_runtime,
        reregister = nv_mod_svg_reregister_runtime,
        factory = build_runtime_handle,
    );
}
