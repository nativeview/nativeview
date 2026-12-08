//! Standalone Web/WASM and SSR showcase for `nativeview-island`.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod app;
pub mod ssr;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web;

pub use app::{
    EXTERNAL_ISLAND_APP, EXTERNAL_ISLAND_HOST_TEST_ID, EXTERNAL_ISLAND_INSTANCE,
    EXTERNAL_ISLAND_SRC, LOAD_REGION_ID, LOAD_REGION_TEST_ID, INTERACTION_REGION_ID,
    INTERACTION_REGION_TEST_ID, IslandShowcaseApp, RoomPreset,
};
pub use ssr::{render_island_ssr, render_showcase_ssr};
