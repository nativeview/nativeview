# `nativeview-motion-web`

Web DOM & SSR adapter for `nativeview-motion`: `MotionWebSystem` compiles each node's `nv.motion`
row into content-addressed native CSS. No script runs per frame; the browser animates everything.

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

## Verification

```bash
cargo test -p nativeview-motion-web
```
