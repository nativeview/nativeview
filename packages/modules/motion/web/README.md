<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-motion-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-motion-web.svg)](https://crates.io/crates/nativeview-motion-web)
[![docs.rs](https://docs.rs/nativeview-motion-web/badge.svg)](https://docs.rs/nativeview-motion-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-motion-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/motion/web)

Web DOM & SSR adapter for `nativeview-motion` ([`MotionWebSystem`](https://docs.rs/nativeview-motion-web/latest/nativeview_motion_web/?search=MotionWebSystem)): zero-JS native CSS
`transition` compilation with springs expressed as CSS `linear()` easings, `@keyframes`
animations, `@starting-style` mount entry poses, scroll-driven animations, and automatic
`@media (prefers-reduced-motion:reduce)` handling. [`waapi_value`](https://docs.rs/nativeview-motion-web/latest/nativeview_motion_web/?search=waapi_value) plays
`nativeview_motion::value` motion values with compiled Web Animations. No script runs per
frame.

- `Transitions` become a `transition` class. Springs become CSS `linear()` easings sampled from the
  closed-form spring, preceded by a `cubic-bezier` declaration for browsers without `linear()`.
- `Animations` (`nv.res.animations`) become `@keyframes nv-kf-<hash>` rules plus an `animation`
  class. Each channel group interpolates only between the steps that set it, and missing `0%`/`100%`
  steps use the node's own value, the same way the native engine evaluates them. Transform
  keyframes are always full `translate() scale() rotate()` lists whose unset axes come from the
  node's `Transform`, so `rotate(360deg)` spins instead of collapsing to a matrix. Percent
  translations (`TranslateUnit::Percent`) are emitted as `%`.
- `StartingPose` (`nv.res.starting_pose`) becomes an `@starting-style{.nv-ss-<hash>.nv-ss-<hash>{...}}`
  rule, so a newly inserted node renders the pose first and its `transition` animates it to the
  authored style.
- `@media (prefers-reduced-motion:reduce)` overrides follow each spec: transitions marked
  `reduced_motion_instant` snap; keyframe animations follow `ReducedMotionBehavior` (`InstantEnd`
  removes the animation unless it is finite and fills forwards, which then jumps to its final pose;
  `Pause` sets `animation-play-state:paused`; `FadeOnly` switches to an opacity-only `@keyframes`;
  `Keep` plays unchanged).

Keyframe animations and scroll-driven animations both use the CSS `animation-*` properties. On a
node that has both, the rule registered last wins and the other one does not play; put them on
separate nodes (for example a wrapper and its child).

```rust
use nativeview_motion::{EasingCurve, SpringSpec, TransitionProperty, TransitionSpec};

let mut css = String::new();
nativeview_motion_web::write_transition_entry(
    &TransitionSpec::new(TransitionProperty::Opacity, 150).easing(EasingCurve::EaseOut),
    &mut css,
);
assert_eq!(css, "opacity 150ms ease-out");

css.clear();
nativeview_motion_web::write_easing_css(EasingCurve::Spring(SpringSpec::bouncy()), &mut css);
assert!(css.starts_with("linear(0,") && css.ends_with(",1)"));

let pose = nativeview_motion::MotionPose::new().opacity(0.0);
assert_eq!(nativeview_motion_web::starting_style_decls(&pose).as_deref(), Some("opacity:0;"));
```

## Motion values (`waapi_value`)

`nativeview_motion::value` motion values play through Web Animations, with no WASM frame loop.

- `compile_waapi_track(&active, &chain)` turns a started animation into `WaapiKeyframePlan` tracks.
  Spring and decay stop times come from `sample_spring_waapi_stops` / `sample_decay_waapi_stops`,
  and every keyframe value is the same closed-form state native hosts step. A top-level
  `with_repeat` becomes a track with WAAPI `iterations` (and `direction: "alternate"` for
  `reverse`; a reversed `use_velocity` binding plays explicit forward + backward cycles so its sign
  flips); `with_delay`, `with_sequence`, and `with_clamp` fold into the keyframes. Derived
  `interpolate` / `interpolate_color` / velocity bindings map every keyframe (`ValueChain`). A
  linear `with_timing` gets keyframes exactly where it crosses a clamp bound or an `interpolate`
  breakpoint, so the browser's linear interpolation reproduces the mapped curve.
- `interrupt_at(&active, current_time_ms / 1000.0)` returns the exact `(value, velocity)` a
  running animation shows, so a replacement animation starts from it with its velocity.
- On `wasm32`, `install_motion_value_driver(values, root)` plays an arena in the page; install one
  arena per surface with that surface's root element. Elements are matched by `data-nv-id`.
  Animations launch with `Element.animate(...)`, resting values are held by zero-duration
  `fill: forwards` animations (the backend's inline styles stay untouched), and transform channels
  animate the registered `--nv-mv-*` custom properties. Only the bound groups are composed
  (`translate` for x/y, `scale` for scale x/y, `rotate`), on top of the node's `transform`; an
  unbound group keeps its stylesheet value. Completion callbacks run from the last track's
  `finish` event.

```rust
use nativeview_motion::value::{with_repeat, with_spring, with_timing, Repeat};
use nativeview_motion::{EasingCurve, MotionPreference, SpringSpec};
use nativeview_motion_web::waapi_value::{
    compile_waapi_track, interrupt_at, ValueChain, WaapiDirection, WaapiValue,
};

let spring = with_spring(120.0, SpringSpec::bouncy()).start(0.0, 0.0, MotionPreference::Full);
let plan = compile_waapi_track(&spring, &ValueChain::default());
assert_eq!(plan.end, Some(WaapiValue::Scalar(120.0)));
assert_eq!(interrupt_at(&spring, 0.1), spring.eval_at(0.1));

let pulse = with_repeat(with_timing(1.0, 400, EasingCurve::EaseInOut), Repeat::Infinite, true);
let plan = compile_waapi_track(&pulse.start(0.0, 0.0, MotionPreference::Full), &ValueChain::default());
assert_eq!(plan.tracks[0].iterations, f64::INFINITY);
assert_eq!(plan.tracks[0].direction, WaapiDirection::Alternate);
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
