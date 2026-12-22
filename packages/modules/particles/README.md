<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-particles`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/particles) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/particles)

Declarative particle emitter table (`nv.particles`), zero-allocation deterministic simulation
pool (`ParticlePool`), and ergonomic `view!` presets for Native View Engine.

`nv.particles` maps to platform-native `CAEmitterLayer` + `CAEmitterCell` on Apple (iOS UIKit,
macOS AppKit, SwiftUI) and a deterministic zero-alloc fixed-capacity particle engine across
Skia, Web Canvas2D, Android Views & Jetpack Compose, Flutter, Windows Direct2D, GTK4, Qt 6,
and TUI.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
