//! Consolidated integration test suite for `nativeview-backend-web`.
//!
//! `wasm_dom.rs` remains standalone because it uses `wasm_bindgen_test` in headless Chrome.

nativeview_test_support::install_counting_allocator!();

#[cfg(feature = "ssr")]
mod support;

mod arrow_owner;
#[cfg(feature = "ssr")]
mod attr_ownership;
#[cfg(feature = "ssr")]
mod clip_squircle_fading;
#[cfg(feature = "ssr")]
mod container_css;
#[cfg(feature = "ssr")]
mod css_class_naming;
#[cfg(feature = "ssr")]
mod decoration;
mod drag_contributors;
#[cfg(feature = "ssr")]
mod extensibility_3p_e2e;
#[cfg(feature = "ssr")]
mod flex_basis_layout_ext;
#[cfg(feature = "ssr")]
mod html_escaping;
#[cfg(feature = "ssr")]
mod inline_paragraph;
#[cfg(feature = "ssr")]
mod interaction_aria_overlay;
mod key_events_guard;
mod key_hooks_alloc;
mod key_interceptor;
#[cfg(feature = "ssr")]
mod media_css;
#[cfg(feature = "ssr")]
mod outline_css;
#[cfg(feature = "ssr")]
mod slot_dispatch_zero_alloc;
#[cfg(feature = "ssr")]
mod snapshot_ssg;
#[cfg(feature = "ssr")]
mod ssr_variants;
#[cfg(all(feature = "ssr", feature = "hydrate", not(target_arch = "wasm32")))]
mod streaming_hydration;
#[cfg(feature = "ssr")]
mod streaming_live;
#[cfg(all(feature = "ssr", feature = "hydrate", not(target_arch = "wasm32")))]
mod streaming_slot_placement;
#[cfg(all(feature = "ssr", feature = "hydrate"))]
mod streaming_ssr_shell;
mod stylesheet_alloc;
