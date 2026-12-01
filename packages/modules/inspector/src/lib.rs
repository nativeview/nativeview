#![cfg_attr(doctest, doc = include_str!("../README.md"))]
//! Pure-spec visual layout inspector capability (`nve-inspector`).
//!
//! Re-exports the platform-agnostic inspector flags, node snapshot, and heat-tracker types
//! shared by the Skia (`nve-inspector-skia`) and Web (`nve-inspector-web`) leaf crates.

pub use nve_layout::{
    CompactEdges, InspectorFlags, InspectorHeatTracker, InspectorNodeSnapshot, LayoutWarningFlags,
    NodeHeat, DEFAULT_FLASH_TTL, MAX_FLASH_RECTS,
};
