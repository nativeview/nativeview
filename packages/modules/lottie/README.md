# `nativeview-lottie` (`nv.lottie`)

Declarative Lottie vector animation module for Native View Engine.

- Parses standard Lottie JSON into a validated flat `LottieAsset` (`FlatResource`) using the workspace JSON scanner (no `serde_json` dependency), or builds animations procedurally in Rust via `LottieBuilder`.
- Evaluates vector layers, parent-child transforms, cubic-bezier keyframe tracks, path morphing, rounded rectangles, ellipses, polystars, fills, strokes, and trim paths with zero heap allocations per frame.
- Renders across Skia, Web Canvas2D, Apple CoreGraphics (iOS UIKit, macOS AppKit, SwiftUI), Android Views, Jetpack Compose, Flutter, Windows Direct2D, GTK4, Qt 6, and TUI.
- Stops scheduling animation frames (0 Hz) whenever playback is paused, scrubbed, finished in `Once` mode, or displaying a reduced-motion poster frame.

## Quick start

```rust
use nativeview_lottie::{LottieAsset, LottieFit, LottieLoopMode, LottieView};
use nativeview_style::TypedStyle;
use nativeview_view::{view, View};

pub fn checkmark_badge(json: &str) -> Result<impl View, nativeview_lottie::LottieParseError> {
    let asset = LottieAsset::from_json(json)?;
    Ok(view! {
        LottieView(
            asset: asset,
            playing: true,
            loop_mode: LottieLoopMode::Once,
            fit: LottieFit::Contain,
            reduced_motion_frame: 58.0,
            style: Some(TypedStyle::new().width_px(160.0).height_px(160.0)),
        )
    })
}
```

See [docs/getting-started.mdx](docs/getting-started.mdx) for scrubbing, playback controls, procedural building, reduced motion, and platform details.
