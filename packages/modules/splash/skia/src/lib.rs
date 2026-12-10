//! Skia desktop leaf of `nativeview-splash` (Direct-FFI host registration helper; full GPU
//! overlay rendering lands in Slice 3).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

use std::sync::Arc;

use nativeview_abi::OwnedHostOps;
use nativeview_splash::{MemorySplash, NvModSplashHostOps, SplashService};

/// Skia desktop splash backend (backed by [`MemorySplash`] until Slice 3 overlay rendering).
pub type SkiaSplash = MemorySplash;

/// Creates a [`SkiaSplash`] backend instance.
pub fn skia_splash() -> Arc<SkiaSplash> {
    Arc::new(SkiaSplash::new())
}

/// Wraps [`skia_splash`] in a [`SplashService`] for `ServiceSlots`.
pub fn skia_splash_service() -> SplashService {
    SplashService::new(skia_splash())
}

/// Boxes [`SkiaSplash`] into a Direct-FFI `NvModSplashHostOps` table.
pub fn skia_splash_host_ops(splash: Arc<SkiaSplash>) -> OwnedHostOps<NvModSplashHostOps> {
    nativeview_splash::box_splash_host_ops(splash)
}
