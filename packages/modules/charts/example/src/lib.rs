#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Standalone interactive charts showcase built on `nativeview-view` and `nativeview-charts`
//! (`Chart`, `ChartSpec`, `ChartKind`, `ChartPalette`, `AxisScale`, `AxisFormat`, `ChartSeries`,
//! `ChartReferenceLine`, `ChartTreemapGroup`, and `ChartHeatmapCell`).

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod scenes;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

pub use app::ShowcaseApp;
pub use scenes::{build_showcase_spec, SpecMetrics, CHART_HEIGHT, CHART_WIDTH};
pub use state::{
    ALL_CHART_KINDS, ChartParams, PalettePreset, kind_label, kind_test_id, kind_title,
};
