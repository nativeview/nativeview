//! Pluggable, zero-allocation scroll physics engine for [Native View Engine](https://nativeview.org).
//!
//! `nativeview-scroll-physics` implements `nativeview_layout::ScrollPhysicsEngine` to drive
//! inertial fling deceleration, asymptotic rubber-band overscroll, smooth discrete mouse-wheel
//! easing, momentum chaining across nested containers, and snap-point settling (`PageSnap`,
//! `FixedExtentSnap`, `DetentSnap`) on top of closed-form solvers in
//! [`nativeview-physics`](https://docs.rs/nativeview-physics). Idle scroll containers pay **0 bytes**
//! of state; up to [`MAX_ACTIVE_SCROLL_ENTRIES`] concurrently animating or stretched containers
//! live in the fixed-capacity [`PooledScrollPhysics`] pool.
//!
//! **Rust-only crate:** `nativeview-scroll-physics` plugs directly into Rust `LaidOutScene` and
//! Skia scroll containers and does not ship Swift, Kotlin, Dart, C++, or TypeScript client
//! bindings. Native hosts (SwiftUI/AppKit, Android/Compose, Flutter, Web DOM) use their platform
//! scroll views; for standalone spring, decay, and rubber-band animation solvers, see
//! [Motion](https://nativeview.org/docs/modules/motion) and
//! [Language SDKs](https://nativeview.org/docs/sdks).
//!
//! ![NativeView Scroll Decay and Overscroll Physics](https://nativeview.org/assets/docs/module-physics.svg)
//!
//! ## Quick Start
//!
//! Use a platform preset via [`PlatformScrollPhysics`] or compose custom boundary, fling, snap,
//! and wheel policies with [`ComposedScrollBehavior`]:
//!
//! ```rust
//! use nativeview_scroll_physics::{
//!     ComposedScrollBehavior, DetentSnap, ExponentialDecayFling, InstantWheel,
//!     PlatformScrollPhysics, RubberBandBoundary, ScrollBehavior, ScrollPhysicsProfile, SnapQuery,
//!     SpringReturn,
//! };
//!
//! fn main() {
//!     // Ready-to-install platform preset (Apple, Android, Windows, or Linux).
//!     let engine = PlatformScrollPhysics::apple();
//!     assert_eq!(engine.profile(), ScrollPhysicsProfile::Apple);
//!
//!     // Or compose a bottom-sheet behavior with inline detents.
//!     let sheet = ComposedScrollBehavior::new()
//!         .with_boundary(RubberBandBoundary::default())
//!         .with_fling(ExponentialDecayFling::default())
//!         .with_snap(DetentSnap::new(&[0.0, 280.0, 640.0]))
//!         .with_wheel(InstantWheel)
//!         .with_spring(SpringReturn::apple());
//!
//!     let target = sheet.snap_target(SnapQuery {
//!         position: 240.0,
//!         velocity: 120.0,
//!         projected_position: 310.0,
//!         viewport: 640.0,
//!         max_offset: 640.0,
//!     });
//!     assert_eq!(target, Some(280.0));
//! }
//! ```
//!
//! ## Platform Support
//!
//! Pure-Rust engine with no platform FFI dependencies; plugs into any host or headless test running
//! `LaidOutScene` (including `SkiaBackend` on macOS, iOS, Android, Windows, and Linux) and compiles
//! cleanly to `wasm32`. On macOS, `synthetic_momentum` defaults to `false` so AppKit native
//! trackpad momentum is not doubled.
//!
//! ## Key Types & Guides
//!
//! - [`PooledScrollPhysics`] & [`PlatformScrollPhysics`] — fixed-pool `ScrollPhysicsEngine`
//!   parameterized by any [`ScrollBehavior`].
//! - [`ScrollPhysicsProfile`] — tuned presets for `Apple`, `Android`, `Windows`, and `Linux`.
//! - [`ComposedScrollBehavior`] — static combinator for [`BoundaryPhysics`], [`FlingPhysics`],
//!   [`SnapPhysics`], [`WheelPhysics`], and [`SpringReturn`].
//! - [`ScrollPhysics`] (`nv.scroll_physics`) — sparse per-container override table (`0 B` when absent).
//! - [`install_platform_scroll_physics`] — installs [`PlatformScrollPhysics::platform_default`] onto
//!   a `LaidOutScene`.
//! - Full guides: `docs/index.mdx`, `docs/getting-started.mdx`,
//!   `docs/behaviors-and-overrides.mdx`, and `docs/testing-and-platforms.mdx`.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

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
pub use nativeview_layout::{
    AxisSnapParams, AxisSnapSolver, ResolvedSnapTarget, SnapItemIndex, SnapItemSpan,
    for_each_snap_item, item_snap_offset,
    resolve_axis_snap, resolve_axis_snap_iter, resolve_scene_active_snap_index,
    resolve_scene_axis_snap, scroll_snap_proximity_threshold,
};
pub use pool::{ActiveScrollEntry, MAX_ACTIVE_SCROLL_ENTRIES, PooledScrollPhysics};
pub use profile::{
    PlatformScrollPhysics, ScrollPhysicsProfile, rubber_band_forward, rubber_band_inverse,
};
pub use table::{ScrollBoundaryMode, ScrollDecelerationPerMs, ScrollPhysics, ScrollSnapMode};

/// Convenience helper installing [`PlatformScrollPhysics::platform_default()`] onto `scene`.
#[inline]
pub fn install_platform_scroll_physics<L: StoreLayoutEngine>(scene: &mut LaidOutScene<L>) {
    scene.set_scroll_physics(Box::new(PlatformScrollPhysics::platform_default()));
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/behaviors-and-overrides.mdx")]
    mod behaviors_and_overrides {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
