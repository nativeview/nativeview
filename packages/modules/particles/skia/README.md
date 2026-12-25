<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-particles-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-particles-skia.svg)](https://crates.io/crates/nativeview-particles-skia)
[![docs.rs](https://docs.rs/nativeview-particles-skia/badge.svg)](https://docs.rs/nativeview-particles-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-particles-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/particles/skia)

Skia [`SkiaTableSystem`](https://docs.rs/nativeview-particles-skia/latest/nativeview_particles_skia/?search=SkiaTableSystem) adapter for `nativeview-particles` (`nv.particles`).

Steps each emitter node's zero-allocation [`ParticlePool`](https://docs.rs/nativeview-particles-skia/latest/nativeview_particles_skia/?search=ParticlePool) on VSync via [`CoalescedWake`](https://docs.rs/nativeview-particles-skia/latest/nativeview_particles_skia/?search=CoalescedWake),
paints Confetti (with 3D tumble foreshortening), Circle, Star, Sparkle, and Ring shapes in
[`SkiaPaintPhase::Foreground`](https://docs.rs/nativeview-particles-skia/latest/nativeview_particles_skia/?search=SkiaPaintPhase%3A%3AForeground), and returns to **0 Hz at rest** (`is_time_varying == false`
and no further wakes once all active particles expire and streaming is off).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
