# `nativeview-motion-web`

Web DOM & SSR adapter for `nativeview-motion`: `MotionWebSystem` compiles each node's `Transitions` into a
content-addressed native CSS `transition` class (springs become CSS `linear()` easings sampled from
the closed-form spring), plus a shared `@media (prefers-reduced-motion:reduce)` override.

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
```

## Verification

```bash
cargo test -p nativeview-motion-web
```
