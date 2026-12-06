//! One integration-test binary for every repository guard that reads the shared [`RepoIndex`]
//! (`nativeview_arch_invariants::repo_index`): the tracked-file list, the cargo package graph and
//! the parsed workspace are built once per process, so folding the guards into one target pays
//! that cost once instead of once per binary.
//!
//! Binaries that install the counting global allocator (`container_query_invariants`,
//! `tier1_focus_shortcut_invariants`) and the slow `module_scaffold_roundtrip` stay separate.

mod app_scene_invariants;
mod crate_dag;
mod close_request_invariants;
mod direct_ffi_guard;
mod drag_drop_invariants;
mod effective_display_invariants;
mod extension_point_invariants;
mod handle_hygiene;
mod host_runtime_and_service_invariants;
mod host_runtimes;
mod hybrid_wasm_client_invariants;
mod hygiene_invariants;
mod linking_android_packaging;
mod os_unification_invariants;
mod paragraph_invariants;
mod placement;
mod rpc_server_purity;
mod scene_facts_invariants;
mod skia_native_invariants;
mod spec_registry;
mod svg_native_invariants;
mod tier1_ui_invariants;
mod tier2_maturity_invariants;
mod top_layer_conformance_invariants;
mod top_layer_invariants;
mod unit_tests;
mod web_host_invariants;
mod web_multi_surface_invariants;
mod widgets_guard;
