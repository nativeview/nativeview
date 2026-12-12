//! `nv_get_interface` (native) and `nv_guest_*` (`wasm32`) export of
//! [`nativeview_example_kitchen_sink_app`]; see `Cargo.toml` for why it is a separate crate.

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(nativeview_example_kitchen_sink_app::KitchenSinkModule);

#[cfg(target_arch = "wasm32")]
nativeview_engine::export_nv_wasm_app!(nativeview_example_kitchen_sink_app::KitchenSinkModule);
