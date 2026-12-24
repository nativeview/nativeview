//! Standalone interactive `nativeview-media-fit` showcase exercising [`nativeview_media_fit::ImageFit`],
//! [`nativeview_media_fit::ImageSampling`], [`nativeview_media_fit::compute_placement`],
//! [`nativeview_media_fit::compute_placement_scaled`],
//! [`nativeview_media_fit::Framing`],
//! [`nativeview_media_fit::compute_scaled_dimensions`],
//! [`nativeview_media_fit::compute_matrix_sampling_flags`], and
//! [`nativeview_media_fit::resolve_sampling_mode`] across Skia desktop and Web/WASM.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
pub mod pattern;
pub mod state;

#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;

#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::ShowcaseApp;
