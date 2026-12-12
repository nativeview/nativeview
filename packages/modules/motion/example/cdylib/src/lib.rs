//! Thin `nv_get_interface` `cdylib` leaf for `nativeview-example-motion-showcase`
//! (`[INV:app-export-leaf-only]`).
#![cfg_attr(doctest, doc = include_str!("../README.md"))]

use nativeview_abi::SurfaceId;
use nativeview_app::{ReactiveAppSpec, ReactiveSurfaceApp};
use nativeview_motion::MotionValues;
use nativeview_view::ReactiveSurface;

/// `ReactiveAppSpec` wiring `MotionShowcaseApp` + `MotionValues::global()` into `nv_get_interface`.
pub struct MotionShowcaseSpec;

impl ReactiveAppSpec for MotionShowcaseSpec {
    fn create_surface(_surface_id: SurfaceId) -> ReactiveSurface {
        nativeview_motion_showcase::create_showcase_surface(MotionValues::global())
    }
}

/// Host-agnostic `NvApp` exported by `libnativeview_motion_showcase_cdylib.{dylib,so,dll}`.
pub type MotionShowcaseNvApp = ReactiveSurfaceApp<MotionShowcaseSpec>;

#[cfg(not(target_arch = "wasm32"))]
nativeview_engine::export_nv_app!(MotionShowcaseNvApp);
