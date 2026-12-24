//! One integration-test binary for every repository guard that reads the shared [`RepoIndex`]
//! (`nativeview_arch_invariants::repo_index`): the tracked-file list, the cargo package graph and
//! the parsed workspace are built once per process, so folding the guards into one target pays
//! that cost once instead of once per binary.
//!
//! Binaries that install the counting global allocator (`container_query`,
//! `tier1_focus_shortcut`) and the slow `module_scaffold_roundtrip` stay separate.

mod app_scene;
mod close_request;
mod crate_dag;
mod direct_ffi_guard;
mod drag_drop;
mod extension_point;
mod handle_hygiene;
mod hosts;
mod hygiene;
mod motion_guard;
mod origins;
mod placement;
mod rendering;
mod rpc_server_purity;
mod scene_facts;
mod spec_registry;
mod unit_tests;
mod widgets_guard;
