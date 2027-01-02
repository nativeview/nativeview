//! Shared, dev-only test tooling: the one counting global allocator ([`alloc`]), the `NodeStore`
//! text reader (`text`, behind the `text` feature) and cross-backend fixtures ([`web_fixtures`]).
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod alloc;
pub mod cargo_artifact;
pub mod golden;
#[cfg(not(target_arch = "wasm32"))]
pub mod growth;
pub mod loader_common;
#[cfg(feature = "origins")]
pub mod origins;
pub mod paths;
#[cfg(not(target_arch = "wasm32"))]
pub mod rustc;
pub mod skip;
#[cfg(feature = "text")]
pub mod text;
pub mod view_fixtures;
pub mod web_fixtures;

pub use alloc::{
    AllocStats, CountingAlloc, assert_counts_only_this_thread, count_allocs, measure_allocs,
    measure_process_allocs, thread_allocs, trace_allocs,
};
pub use golden::rgb_l1;
pub use paths::{file_uri, file_uri_with_authority, slashes, toml_string};
pub use skip::{SKIP_REPORT_ENV, require_env_var, skip, skip_required_in_ci};
