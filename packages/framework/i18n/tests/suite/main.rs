//! Consolidated integration test binary for `nativeview-i18n`.
//!
//! `tests/wasm_intl.rs` stays standalone because it uses `wasm_bindgen_test`.

nativeview_test_support::install_counting_allocator!();

#[cfg(feature = "builtin-fallback")]
mod format_pseudo_catalog;
mod locale_and_plural;
#[cfg(feature = "builtin-fallback")]
mod message_and_fuzz;
mod native_backend;
mod parsing_formatting_collation;
mod timezone_and_dst;
#[cfg(feature = "builtin-fallback")]
mod zero_alloc;
