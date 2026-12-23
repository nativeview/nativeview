//! Standalone Web/WASM and SSR showcase for `nativeview-web-element`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
pub mod ssr;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::{
    CORE_FALLBACK_ARIA_LABEL, ELEMENT_OWNED_ARIA_LABEL, STATUS_CARD_TAG, STATUS_CARD_TEST_ID,
    StatusTone, WebElementShowcaseApp, build_status_card_attrs,
};
pub use ssr::{render_custom_element_ssr, render_showcase_ssr};
