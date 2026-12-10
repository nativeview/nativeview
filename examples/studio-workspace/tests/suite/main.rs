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
#[cfg(all(
    feature = "filesystem",
    feature = "secure-store",
    not(target_arch = "wasm32")
))]
mod direct_filesystem;
#[cfg(all(
    feature = "filesystem",
    feature = "secure-store",
    not(target_arch = "wasm32")
))]
mod direct_host_lifecycle;
#[cfg(all(
    feature = "filesystem",
    feature = "secure-store",
    not(target_arch = "wasm32")
))]
mod direct_keychain;
#[cfg(all(
    feature = "filesystem",
    feature = "secure-store",
    not(target_arch = "wasm32")
))]
mod direct_linking;
mod docs_markdown;
mod host_env;
mod layout;
mod palette_input;
mod persistence_docs;
mod render_scope;
mod router_sdk_traits;
mod storage_persistence;
mod store_alloc;
mod sync;
mod theme;
