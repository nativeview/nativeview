//! Consolidated integration test suite for `nativeview-studio-workspace-app`.

nativeview_test_support::install_counting_allocator!();

mod common;
#[cfg(all(
    feature = "filesystem",
    feature = "secure-store",
    not(target_arch = "wasm32")
))]
mod direct_services;

mod app;
mod docs_markdown;
mod host_env;
mod layout;
#[cfg(feature = "origins")]
mod origins;
mod palette_input;
mod persistence_docs;
mod render_scope;
mod router_sdk_traits;
mod storage_persistence;
mod store_alloc;
mod sync;
mod theme;
