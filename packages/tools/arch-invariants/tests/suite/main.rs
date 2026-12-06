//! One integration-test binary for every repository guard that reads the shared [`RepoIndex`]
//! (`nativeview_arch_invariants::repo_index`): the tracked-file list, the cargo package graph and
//! the parsed workspace are built once per process, so folding the guards into one target pays
//! that cost once instead of once per binary.
//!
//! Binaries that install the counting global allocator (`container_query`,
//! `tier1_focus_shortcut`) and the slow `module_scaffold_roundtrip` stay separate.

mod app_scene;
mod crate_dag;
mod close_request;
mod direct_ffi_guard;
mod drag_drop;
mod effective_display;
mod extension_point;
mod handle_hygiene;
mod host_runtime_and_service;
mod host_runtimes;
mod hybrid_wasm_client;
mod hygiene;
mod linking_android_packaging;
mod os_unification;
mod paragraph;
mod placement;
mod rpc_server_purity;
mod scene_facts;
mod skia_native;
mod spec_registry;
mod svg_native;
mod tier1_ui;
mod tier2_maturity;
mod top_layer_conformance;
mod top_layer;
mod unit_tests;
mod web_host;
mod web_multi_surface;
mod widgets_guard;
