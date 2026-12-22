<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-lottie`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/lottie) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/lottie)

Standalone Lottie-class vector animation player (`nv.lottie` / `nv.res.lottie`) for
Native View Engine.

Parses standard Lottie JSON with zero `serde_json` (`nativeview_codec::json::JsonScanner`) into
a flat validated `LottieAsset` (`FlatResource`), evaluates frames into reusable scratch
buffers with **0 heap allocations per frame**, idles at **0 Hz** when paused, scrubbed,
finished, or under `prefers-reduced-motion`, and renders natively across Skia, Web Canvas2D,
Apple CoreGraphics / SwiftUI, Android Views / Compose, Flutter, Direct2D, GTK4, Qt 6, and TUI.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
