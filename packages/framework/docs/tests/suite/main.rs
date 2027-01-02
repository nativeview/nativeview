//! Consolidated integration test binary for `nativeview-docs`.
#![cfg(test)]

nativeview_test_support::install_counting_allocator!();

mod common;

mod api_multilang;
mod api_reference;
mod code_highlighter;
mod design_system_demos;
mod embeddable;
mod external_links;
mod persistent_stage;
mod popover;
mod remote_failures;
mod safe_area;
#[cfg(not(target_arch = "wasm32"))]
mod scroll_spy_and_copy_reset;
mod site;
mod table_layout;
mod tabs;
mod workbench;
#[cfg(not(target_arch = "wasm32"))]
mod zero_alloc;
