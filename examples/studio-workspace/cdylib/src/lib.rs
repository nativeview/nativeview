//! `nv_get_interface` export of [`nativeview_studio_workspace_app`]; see `Cargo.toml` for why it is a separate crate.

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(nativeview_studio_workspace_app::StudioWorkspaceModule);
