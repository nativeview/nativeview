//! Consolidated integration test suite for `nativeview-backend-web`.
//!
//! `wasm_dom.rs` remains standalone because it uses `wasm_bindgen_test` in headless Chrome.

nativeview_test_support::install_counting_allocator!();

#[cfg(feature = "ssr")]
mod support;

mod arrow_owner;
#[cfg(feature = "ssr")]
mod attr_ownership;
mod css;
mod drag_contributors;
#[cfg(feature = "ssr")]
mod extensibility_3p_e2e;
#[cfg(feature = "ssr")]
mod html_escaping;
#[cfg(feature = "ssr")]
mod inline_paragraph;
#[cfg(feature = "ssr")]
mod interaction_aria_overlay;
mod keys;
#[cfg(feature = "ssr")]
mod s7_borders_corners;
#[cfg(feature = "ssr")]
mod s8_visual_text;
#[cfg(feature = "ssr")]
mod slot_dispatch_zero_alloc;
mod streaming;
