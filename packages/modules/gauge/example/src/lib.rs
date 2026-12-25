#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Standalone interactive gauge showcase built on `nativeview-view` and `nativeview-gauge`
//! (`Gauge`, `GaugeStyle`, `GaugeValue`, and `Gauge::normalize`).

pub mod app;
pub mod dials;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

pub use dials::{DialGallery, DIAL_SIZE};
pub use app::{CIRCULAR_SIZE, LINEAR_HEIGHT, LINEAR_WIDTH, ShowcaseApp};
pub use state::{
    GaugeParams, GaugeRange, GaugeStep, GaugeTint, INHERITED_TEXT_COLOR,
};
