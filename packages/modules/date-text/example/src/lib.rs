#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Standalone interactive `DateText` showcase built on `nativeview-view` and
//! `nativeview-date-text` (`DateText`, `DateTextMode`, `StackTextBuf`, `write_iso8601_utc`,
//! and `DateTextTickHook`).

pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::{ShowcaseApp, STAGE_HEIGHT, STAGE_WIDTH};
pub use state::{
    ALL_MODES, DateTextSpec, EPOCH_LEAP_DAY_2024, EPOCH_PRE_1970, EPOCH_SOLSTICE_2030,
    EpochPreset, REFERENCE_EPOCH_S, TimestampPreset, mode_description, mode_label, mode_test_id,
};
