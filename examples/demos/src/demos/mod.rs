//! Interactive demo implementations.
//!
//! Each submodule is self-contained and exposes `pub fn preview() -> AnyView` and
//! `pub fn view() -> AnyView` so individual demos can evolve independently.

pub mod crm;
pub mod flight_search;
pub mod fluid_sheet;
pub mod like_burst;
pub mod mobile_craft;
pub mod motion_catalog;
pub mod rolling_otp;
pub mod shader_field;
pub mod shared_deck;
pub mod tactile_controls;
pub mod tactile_dial;

use nativeview_abi::ColorRgba;

/// Shorthand for [`ColorRgba::rgb`] shared across demo palettes.
#[inline]
pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> ColorRgba {
    ColorRgba::rgb(r, g, b)
}

/// Shorthand for [`ColorRgba::rgba`] shared across demo palettes.
#[inline]
pub(crate) const fn rgba(r: u8, g: u8, b: u8, a: u8) -> ColorRgba {
    ColorRgba::rgba(r, g, b, a)
}
