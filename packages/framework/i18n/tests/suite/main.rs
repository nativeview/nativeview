//! Consolidated integration test binary for `nativeview-i18n`.
//!
//! `tests/wasm_intl.rs` stays standalone because it uses `wasm_bindgen_test`.

nativeview_test_support::install_counting_allocator!();

mod format_pseudo_catalog;
mod locale_and_plural;
mod message_and_fuzz;
mod native_backend;
mod zero_alloc;
