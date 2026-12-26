<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-physics`

[![crates.io](https://img.shields.io/crates/v/nativeview-physics.svg)](https://crates.io/crates/nativeview-physics)
[![docs.rs](https://docs.rs/nativeview-physics/badge.svg)](https://docs.rs/nativeview-physics)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-physics) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/core/physics)

Zero-dependency, zero-allocation closed-form physics and timing-curve solvers shared across
Native View Engine's layout, scroll, motion, and UI layers.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-physics-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-physics-light.svg">
  <img alt="NativeView Analytical Spring and Decay Physics" src="https://nativeview.org/assets/docs/module-physics-light.svg">
</picture>

Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
crate (which re-exports this crate as `nativeview::physics`). Depend on `nativeview-physics`
directly when building custom animations, inertial scroll controllers, or gesture recognizers
that need unconditionally stable analytical solvers with zero heap allocations.

All value types are small `Copy` structs evaluated internally in `f64` for step-size-invariant
numerical stability across arbitrary frame deltas (`1ms`, `8.3ms`, `16.6ms`, or `250ms` hitches)
while exposing ergonomic `f32` APIs.

## Quick Start

```rust
use nativeview_physics::{
    CubicBezier, DecaySpec, DecayState, RubberBandSpec, SpringSpec, SpringState,
};

// Closed-form interruptible spring:
let spec = SpringSpec::snappy();
let mut spring = SpringState::new(0.0, 100.0);
spring.step(&spec, 1.0 / 60.0);
assert!(spring.value > 0.0);

// Inertial scroll momentum with exact stopping projection:
let decay = DecaySpec::apple();
let projected = decay.projected_distance(1200.0);
let mut momentum = DecayState::new(0.0, 1200.0);
momentum.step(&decay, 0.1);
assert!(momentum.value > 0.0 && momentum.value < projected);

// Apple-style rubber-band overscroll and CSS cubic-bezier easing:
let damped = RubberBandSpec::APPLE.forward(80.0, 400.0);
assert!(damped > 0.0 && damped < 80.0);
assert!(CubicBezier::EASE_OUT.evaluate(0.5) > 0.5);
```

## Architecture & Key Types

- [`SpringSpec`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=SpringSpec) & [`SpringState`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=SpringState) — Analytical damped harmonic oscillator covering
  under-damped, critically-damped, and over-damped regimes with velocity-preserving retargeting,
  random-access evaluation ([`SpringState::eval_at`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=SpringState%3A%3Aeval_at)), and exact settle time
  ([`SpringState::settle_duration_s`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=SpringState%3A%3Asettle_duration_s)).
- [`DecaySpec`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=DecaySpec) & [`DecayState`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=DecayState) — Exponential scroll deceleration with exact boundary
  intersection ([`DecaySpec::time_to_reach`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=DecaySpec%3A%3Atime_to_reach)), snap-target launch velocity inversion, and
  random-access evaluation ([`DecayState::eval_at`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=DecayState%3A%3Aeval_at), [`DecayState::eval_at_clamped`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=DecayState%3A%3Aeval_at_clamped)).
- [`WaapiStop`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=WaapiStop), [`sample_spring_waapi_stops`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=sample_spring_waapi_stops) & [`sample_decay_waapi_stops`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=sample_decay_waapi_stops) — Allocation-free
  Web Animations keyframe sampling of spring and decay trajectories.
- [`FlipFlight4D`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=FlipFlight4D), [`HeroRect`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=HeroRect) & [`FlipTransform`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=FlipTransform) — 4-axis spring-driven shared-element /
  FLIP flights with mid-flight retargeting, scroll shifting, and gesture scrubbing, plus
  [`inverse_child_scale`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=inverse_child_scale), [`compensated_border_radius`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=compensated_border_radius), and [`alpha_compensated_crossfade`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=alpha_compensated_crossfade).
- [`RubberBandSpec`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=RubberBandSpec) & [`StretchResistance`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=StretchResistance) — Resistance against a pull, with and without a
  limit, with exact forward/inverse mapping.
- [`Tether`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=Tether) — A rigid body on an elastic strap that can be dragged, thrown and turned around.
- [`SmoothWheelSpec`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=SmoothWheelSpec) — Step-size-invariant exponential smoothing for discrete wheel detents.
- [`VelocityTracker`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=VelocityTracker) & [`VelocityTrackerConfig`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=VelocityTrackerConfig) — Zero-allocation EMA gesture velocity
  estimator.
- [`EasingCurve`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=EasingCurve), [`CubicBezier`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=CubicBezier), & [`StepPosition`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=StepPosition) — CSS timing functions and normalized
  spring curves.
- [`StylusStrokePredictor`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=StylusStrokePredictor) & [`PalmRejectionFilter`](https://docs.rs/nativeview-physics/latest/nativeview_physics/?search=PalmRejectionFilter) — Zero-allocation 240 Hz stylus ink
  prediction, W3C tilt/azimuth geometry, pressure shaping, and palm rejection.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
