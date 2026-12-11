# `nativeview-motion-skia`

Compositor adapter for `nativeview-motion`: `MotionDriver` is a `CompositorFrameHook` that animates each node's
declarative `Motion` transitions (colors, radius, opacity, transform) on the Skia frame clock and
lets the host's display link sleep once everything settled.

It runs the same `nativeview_motion::engine` channel state machine as native hosts: a spring
interrupted mid-flight keeps its live velocity, transition delays hold the painted value, and
`prefers-reduced-motion` snaps transitions that opt into it.

```rust
use nativeview_backend_skia::SkiaBackend;
use nativeview_motion_skia::MotionDriver;

let mut skia = SkiaBackend::new();
skia.register_frame_hook(MotionDriver::new());
assert!(!skia.needs_next_frame());
```

`MotionValueSkiaHook` paints a `nativeview_motion::value` arena: channels bound with
`.motion_x(..)`, `.motion_opacity(..)`, `.motion_bg(..)`, ... override the painted transform and
visual values straight from the arena (transform and opacity on the compositor tier, colors and
radius on the paint tier), without committing to `NodeStore` or re-rendering components.
Register it after `MotionDriver`: frame hooks apply in registration order, so a bound channel
replaces the declarative value of that channel and unbound channels keep animating.

```rust
use nativeview_backend_skia::SkiaBackend;
use nativeview_motion::MotionValues;
use nativeview_motion_skia::{MotionDriver, MotionValueSkiaHook};

let mut skia = SkiaBackend::new();
skia.register_frame_hook(MotionDriver::new());
skia.register_frame_hook(MotionValueSkiaHook::new(MotionValues::global()));
assert!(!skia.needs_next_frame());
```

## Verification

```bash
cargo test -p nativeview-motion-skia
```
