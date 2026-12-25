<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-particles`

[![crates.io](https://img.shields.io/crates/v/nativeview-particles.svg)](https://crates.io/crates/nativeview-particles)
[![docs.rs](https://docs.rs/nativeview-particles/badge.svg)](https://docs.rs/nativeview-particles)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/particles) · [API Reference](https://docs.rs/nativeview-particles) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/particles)

Declarative particle emitter table (`nv.particles`), zero-allocation deterministic simulation
pool ([`ParticlePool`](https://docs.rs/nativeview-particles/latest/nativeview_particles/?search=ParticlePool)), and ergonomic `view!` presets for Native View Engine.

`nv.particles` maps to platform-native `CAEmitterLayer` + `CAEmitterCell` on Apple (iOS UIKit,
macOS AppKit, SwiftUI) and a deterministic zero-alloc fixed-capacity particle engine across
Skia, Web Canvas2D, Android Views & Jetpack Compose, Flutter, Windows Direct2D, GTK4, Qt 6,
and TUI.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
