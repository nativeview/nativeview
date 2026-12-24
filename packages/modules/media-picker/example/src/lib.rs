//! Standalone interactive media-picker showcase library.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
pub mod state;

pub use app::MediaPickerShowcaseApp;
