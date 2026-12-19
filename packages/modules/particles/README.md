# `nativeview-particles` (`nv.particles`)

Declarative particle emitter capability module for Native View Engine.

- **Apple (iOS UIKit, macOS AppKit, SwiftUI)**: uses native `CAEmitterLayer` and `CAEmitterCell` with cached shape `CGImage` sprites and hit-test pass-through.
- **Skia, Web Canvas2D, Android Views, Jetpack Compose, Flutter, Windows Direct2D, GTK4, Qt 6, and TUI**: runs a deterministic fixed-capacity (`512` particles) zero-allocation simulation pool (`ParticlePool`) that idles at 0 Hz once active particles expire and streaming is off.

## Quick start

```rust
use nativeview_abi::Dimension;
use nativeview_particles::{ParticleEmitter, ParticleSpec};
use nativeview_reactive::LocalSignal;
use nativeview_style::TypedStyle;
use nativeview_view::view;

let burst_seq = LocalSignal::new(0u32);

view! {
    ParticleEmitter(
        spec: ParticleSpec::confetti(),
        burst_seq: move || burst_seq.get(),
        style: Some(
            TypedStyle::new()
                .position_absolute()
                .inset_top(Dimension::Points(0.0))
                .inset_right(Dimension::Points(0.0))
                .inset_bottom(Dimension::Points(0.0))
                .inset_left(Dimension::Points(0.0)),
        ),
    )
}
```

Increment `burst_seq` to trigger a one-shot burst, or switch to continuous emission with `ParticleSpec::sparkles().stream(24.0)`. `ParticleEmitter` defaults to `PointerEvents::None` so interactive controls underneath stay clickable during active bursts.

See [docs/getting-started.mdx](docs/getting-started.mdx) for presets, reduced-motion handling, and platform details.
