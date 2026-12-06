//! Pluggable, zero-allocation scroll physics engine, composable Flutter-style [`ScrollBehavior`]
//! decorators, platform presets ([`ScrollPhysicsProfile`] / [`PlatformScrollPhysics`]), and
//! sparse per-container [`ScrollPhysics`] (`nv.scroll_physics`) overrides.
//!
//! Backed directly by `nativeview-physics` closed-form solvers (`DecaySpec`, `RubberBandSpec`,
//! `SmoothWheelSpec`, `SpringSpec`/`SpringState`, `VelocityTracker`) with zero duplicated math.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

mod axis;
mod behavior;
mod pool;
mod profile;
mod resolve;
mod table;

use nativeview_layout::{LaidOutScene, StoreLayoutEngine};

pub use axis::{ActiveScrollAxis, AxisPhase};
pub use behavior::{
    BoundaryPhysics, ClampBoundary, ComposedScrollBehavior, DetentSnap, ExponentialDecayFling,
    FixedExtentSnap, FlingPhysics, FreeScroll, InstantWheel, MAX_DETENT_STOPS, NoFling,
    ExplicitRubberBandBoundary, PageSnap, RubberBandBoundary, ScrollBehavior, SmoothWheel,
    SnapPhysics, SnapQuery, SpringReturn, WheelPhysics,
};
pub use pool::{ActiveScrollEntry, MAX_ACTIVE_SCROLL_ENTRIES, PooledScrollPhysics};
pub use profile::{
    PlatformScrollPhysics, ScrollPhysicsProfile, rubber_band_forward, rubber_band_inverse,
};
pub use table::{ScrollBoundaryMode, ScrollPhysics, ScrollSnapMode};

/// Convenience helper installing [`PlatformScrollPhysics::platform_default()`] onto `scene`.
#[inline]
pub fn install_platform_scroll_physics<L: StoreLayoutEngine>(scene: &mut LaidOutScene<L>) {
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::platform_default()));
}
