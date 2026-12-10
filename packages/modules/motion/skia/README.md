# `nativeview-motion-skia`

Skia adapter for `nativeview-motion`: `MotionDriver` is a `SkiaFrameHook` that animates each node's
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

## Verification

```bash
cargo test -p nativeview-motion-skia
```
