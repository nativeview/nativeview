<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-scroll-physics`

[![crates.io](https://img.shields.io/crates/v/nativeview-scroll-physics.svg)](https://crates.io/crates/nativeview-scroll-physics)
[![docs.rs](https://docs.rs/nativeview-scroll-physics/badge.svg)](https://docs.rs/nativeview-scroll-physics)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/scroll-physics) · [API Reference](https://docs.rs/nativeview-scroll-physics) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/scroll-physics)

Pluggable, zero-allocation scroll physics engine for [Native View Engine](https://nativeview.org).

`nativeview-scroll-physics` implements `nativeview_layout::ScrollPhysicsEngine` to drive
inertial fling deceleration, asymptotic rubber-band overscroll, smooth discrete mouse-wheel
easing, momentum chaining across nested containers, and snap-point settling (`PageSnap`,
`FixedExtentSnap`, `DetentSnap`) on top of closed-form solvers in
[`nativeview-physics`](https://docs.rs/nativeview-physics). Idle scroll containers pay **0 bytes**
of state; up to [`MAX_ACTIVE_SCROLL_ENTRIES`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=MAX_ACTIVE_SCROLL_ENTRIES) concurrently animating or stretched containers
live in the fixed-capacity [`PooledScrollPhysics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=PooledScrollPhysics) pool.

**Rust-only crate:** `nativeview-scroll-physics` plugs directly into Rust `LaidOutScene` and
Skia scroll containers and does not ship Swift, Kotlin, Dart, C++, or TypeScript client
bindings. Native hosts (SwiftUI/AppKit, Android/Compose, Flutter, Web DOM) use their platform
scroll views; for standalone spring, decay, and rubber-band animation solvers, see
[Motion](https://nativeview.org/docs/modules/motion) and
[Language SDKs](https://nativeview.org/docs/sdks).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-physics-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-physics-light.svg">
  <img alt="NativeView Scroll Decay and Overscroll Physics" src="https://nativeview.org/assets/docs/module-physics-light.svg">
</picture>

## Quick Start

Use a platform preset via [`PlatformScrollPhysics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=PlatformScrollPhysics) or compose custom boundary, fling, snap,
and wheel policies with [`ComposedScrollBehavior`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=ComposedScrollBehavior):

```rust
use nativeview_scroll_physics::{
    ComposedScrollBehavior, DetentSnap, ExponentialDecayFling, InstantWheel,
    PlatformScrollPhysics, RubberBandBoundary, ScrollBehavior, ScrollPhysicsProfile, SnapQuery,
    SpringReturn,
};

fn main() {
    // Ready-to-install platform preset (Apple, Android, Windows, or Linux).
    let engine = PlatformScrollPhysics::apple();
    assert_eq!(engine.profile(), ScrollPhysicsProfile::Apple);

    // Or compose a bottom-sheet behavior with inline detents.
    let sheet = ComposedScrollBehavior::new()
        .with_boundary(RubberBandBoundary::default())
        .with_fling(ExponentialDecayFling::default())
        .with_snap(DetentSnap::new(&[0.0, 280.0, 640.0]))
        .with_wheel(InstantWheel)
        .with_spring(SpringReturn::apple());

    let target = sheet.snap_target(SnapQuery {
        position: 240.0,
        velocity: 120.0,
        projected_position: 310.0,
        viewport: 640.0,
        max_offset: 640.0,
    });
    assert_eq!(target, Some(280.0));
}
```

## Platform Support

Pure-Rust engine with no platform FFI dependencies; plugs into any host or headless test running
`LaidOutScene` (including `SkiaBackend` on macOS, iOS, Android, Windows, and Linux) and compiles
cleanly to `wasm32`. On macOS, `synthetic_momentum` defaults to `false` so AppKit native
trackpad momentum is not doubled.

## Key Types & Guides

- [`PooledScrollPhysics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=PooledScrollPhysics) & [`PlatformScrollPhysics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=PlatformScrollPhysics) — fixed-pool `ScrollPhysicsEngine`
  parameterized by any [`ScrollBehavior`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=ScrollBehavior).
- [`ScrollPhysicsProfile`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=ScrollPhysicsProfile) — tuned presets for `Apple`, `Android`, `Windows`, and `Linux`.
- [`ComposedScrollBehavior`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=ComposedScrollBehavior) — static combinator for [`BoundaryPhysics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=BoundaryPhysics), [`FlingPhysics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=FlingPhysics),
  [`SnapPhysics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=SnapPhysics), [`WheelPhysics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=WheelPhysics), and [`SpringReturn`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=SpringReturn).
- [`ScrollPhysics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=ScrollPhysics) (`nv.scroll_physics`) — sparse per-container override table (`0 B` when absent).
- [`install_platform_scroll_physics`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=install_platform_scroll_physics) — installs [`PlatformScrollPhysics::platform_default`](https://docs.rs/nativeview-scroll-physics/latest/nativeview_scroll_physics/?search=PlatformScrollPhysics%3A%3Aplatform_default) onto
  a `LaidOutScene`.
- Full guides: `docs/index.mdx`, `docs/getting-started.mdx`,
  `docs/behaviors-and-overrides.mdx`, and `docs/testing-and-platforms.mdx`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
