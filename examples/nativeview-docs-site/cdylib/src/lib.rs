//! `nv_get_interface` export of [`nativeview_docs_site`]; see `Cargo.toml` for why it is a separate crate.

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(nativeview_docs_site::DocsSiteModule);
