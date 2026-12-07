//! Standalone Desktop Skia and Web/WASM dogfood showcase for `nativeview-native-component`.
//!
//! Imports `specs/RatingCardNativeComponent.ts` through `nativeview_codegen::import_rn_file` in
//! `build.rs` and exposes the generated `rating_card` bindings alongside host factory registration
//! for Skia and Web.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

include!(concat!(env!("OUT_DIR"), "/imported.rs"));

pub mod actions;
pub mod app;
#[cfg(not(target_arch = "wasm32"))]
pub mod desktop;
pub mod state;
#[cfg(all(target_arch = "wasm32", feature = "web"))]
pub mod web_mount;

use nativeview_abi::SurfaceId;
use nativeview_view::ReactiveSurface;

use crate::app::NativeComponentShowcaseApp;

/// Unregistered component name mounted alongside `rating_card::RatingCard` to demonstrate the
/// canonical magenta placeholder across every host.
pub const UNREGISTERED_COMPONENT_NAME: &str = "LegacyUnregisteredBanner";

/// Web Custom Element tag registered for [`rating_card::COMPONENT_NAME`].
pub const RATING_CARD_ELEMENT_TAG: &str = "nv-rating-card";

/// Creates the reactive surface hosting [`NativeComponentShowcaseApp`].
#[must_use]
pub fn create_native_component_surface() -> ReactiveSurface {
    ReactiveSurface::new(SurfaceId::ROOT, NativeComponentShowcaseApp::new)
}
