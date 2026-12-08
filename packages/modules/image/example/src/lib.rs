#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Standalone interactive `Image` showcase built on `nativeview-view`, `nativeview-ui`, and
//! `nativeview-image` (`Image`, `ImageFit`, `ImageSampling`, `ImageSrc`, `encode_rgba_png`).

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::ShowcaseApp;
pub use state::{
    ALL_FITS, ALL_SAMPLINGS, ImageAsset, ImagePreset, StageShape, TintPreset, compare_fit_test_id,
    fit_css_value, fit_label, fit_test_id, sampling_label, sampling_test_id,
};
