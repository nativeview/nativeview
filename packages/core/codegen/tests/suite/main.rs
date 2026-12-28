//! Consolidated integration test suite for `nativeview-codegen`.
//!
//! `hybrid_web_host_glue` and `web_host_js_typecheck` stay standalone binaries because
//! module docs and `docs/iteration-speed.md` invoke them directly with `--test`.

nativeview_test_support::install_counting_allocator!();

#[path = "../common/mod.rs"]
mod common;

mod abi;
mod alloc_guard;
mod direct_alloc_guards;
mod export;
mod export_native_compile;
mod export_native_compile_nitro;
mod hybrid;
mod rn_spec;
mod runtime_signature;
mod security_fuzz;
mod surface_scoped;
