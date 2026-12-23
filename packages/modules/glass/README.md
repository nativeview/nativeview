<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-glass`

[![crates.io](https://img.shields.io/crates/v/nativeview-glass.svg)](https://crates.io/crates/nativeview-glass)
[![docs.rs](https://docs.rs/nativeview-glass/badge.svg)](https://docs.rs/nativeview-glass)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/glass) · [API Reference](https://docs.rs/nativeview-glass) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/glass)

Declarative Liquid Glass material table (`nv.glass`) and merging group container for
[Native View Engine](https://nativeview.org).

`nv.glass` maps to platform-native Liquid Glass on Apple OS 26+ (`UIGlassEffect` /
`UIGlassContainerEffect` on UIKit, `NSGlassEffectView` / `NSGlassEffectContainerView` on AppKit,
`.glassEffect(...)` / `GlassEffectContainer` on SwiftUI) and shader-backed lens refraction +
blur + saturation + specular rim + smooth-union shape merging on Skia (SkSL), Android 13+ Views
& Compose (AGSL), Flutter (`FragmentProgram`), Web (Chromium SVG `feDisplacementMap` + CSS
`backdrop-filter` fallback), Windows Direct2D, GTK4, Qt 6, and TUI.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
