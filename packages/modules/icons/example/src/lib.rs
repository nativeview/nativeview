//! Standalone interactive `nativeview-icons` showcase exercising `IconPackBuilder`, `IconPack`,
//! `OwnedIconPack`, `IconRegistry`, `IconFlags::MIRROR_RTL`, and `IconPack::suggest` across Skia
//! desktop and Web/WASM.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
pub mod app;
pub mod state;

#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;

#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::ShowcaseApp;
