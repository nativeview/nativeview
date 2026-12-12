//! `nv_get_interface` (native) and `nv_guest_*` (`wasm32`) export of [`nativeview_docs_site`];
//! see `Cargo.toml` for why it is a separate crate.

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(nativeview_docs_site::DocsSiteModule);

#[cfg(target_arch = "wasm32")]
nativeview_engine::export_nv_wasm_app!(nativeview_docs_site::DocsSiteModule);
