//! Loadable per-module `cdylib` and `wasm32` Direct-FFI exports for `nativeview-i18n`.
//!
//! Built via `cargo xtask module build i18n` (sets `NV_BUILD_RUST_MODULE=1` + `--features cdylib`).
//! On native targets, links dynamically against the shared `libnv_runtime` and auto-registers the
//! `I18n` service on `libnv_runtime`'s router at library load time via
//! [`nativeview_abi::export_rust_module_runtime!`].

use crate::direct::DirectI18nEngine;

export_i18n_direct!(DirectI18nEngine, crate::spec);

#[cfg(target_arch = "wasm32")]
nativeview_abi::export_wasm_direct_alloc!();

#[cfg(not(target_arch = "wasm32"))]
mod native_runtime {
    use nativeview_abi::RustServiceHandle;

    use crate::runtime_service::i18n_runtime_service;

    fn build_runtime_handle() -> RustServiceHandle {
        i18n_runtime_service()
    }

    nativeview_abi::export_rust_module_runtime!(
        register = nv_mod_i18n_register_runtime,
        unregister = nv_mod_i18n_unregister_runtime,
        reregister = nv_mod_i18n_reregister_runtime,
        factory = build_runtime_handle,
    );
}
