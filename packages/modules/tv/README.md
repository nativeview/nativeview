<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-tv`

[![crates.io](https://img.shields.io/crates/v/nativeview-tv.svg)](https://crates.io/crates/nativeview-tv)
[![docs.rs](https://docs.rs/nativeview-tv/badge.svg)](https://docs.rs/nativeview-tv)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/tv) · [API Reference](https://docs.rs/nativeview-tv) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/tv)

2D spatial focus navigation, TV remote and gamepad input normalization, and title-safe
overscan geometry for [Native View Engine](https://docs.rs/nativeview).

`nativeview-tv` pairs a deterministic, zero-allocation [`SpatialFocusEngine`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=SpatialFocusEngine) (geometric
directional scoring, explicit neighbor overrides, bounded per-group LRU memory, modal focus
traps, and per-action auto-repeat throttling) with `nativeview-layout` ([`SpatialFocusPolicy`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=SpatialFocusPolicy)),
`nv_runtime::SurfaceRuntime` ([`TvRuntimeInput`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=TvRuntimeInput), behind the default `runtime` feature),
TV browser key normalization ([`map_web_tv_key`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=map_web_tv_key)), W3C Gamepad polling ([`GamepadRepeater`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=GamepadRepeater)),
and title-safe overscan math ([`TvOverscanInsets`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=TvOverscanInsets)).

## Quick Start

```rust
use nativeview_store::NodeId;
use nativeview_tv::{
    map_web_tv_key, FocusDirection, RemoteAction, SpatialFocusEngine, SpatialFocusNode,
    SpatialRect, TvOverscanInsets, WebKeyInput, WebTvPlatform,
};

fn main() {
    let mut engine = SpatialFocusEngine::new();
    let left = NodeId::from_raw(1).expect("non-null node id");
    let right = NodeId::from_raw(2).expect("non-null node id");
    engine.register_all([
        SpatialFocusNode::new(left, SpatialRect::new(0.0, 0.0, 200.0, 120.0)),
        SpatialFocusNode::new(right, SpatialRect::new(240.0, 0.0, 200.0, 120.0)),
    ]);
    assert!(engine.set_focus(left));
    assert_eq!(engine.move_focus(FocusDirection::Right), Some(right));

    let safe = TvOverscanInsets::STANDARD_1080P_DP.safe_rect(960.0, 540.0);
    assert_eq!((safe.width, safe.height), (864.0, 486.0));

    let ev = WebKeyInput { key: "Unidentified", key_code: 10009, ..WebKeyInput::default() };
    assert_eq!(map_web_tv_key(WebTvPlatform::Tizen, &ev), Some(RemoteAction::Back));
}
```

## Platforms & Guides

- **Rust Core & Desktop (`Skia`, headless)**: Full `nativeview-tv` API with zero OS bindings.
- **Web / Smart TV (`wasm32`)**: Pair with `nativeview-tv-web` (`WebTvController`) for Tizen,
  webOS, HbbTV, Xbox Edge, PlayStation, Android TV WebView, and desktop browsers.
- **Android TV / Fire TV**: Pair with the pure-Kotlin `io.github.nativeview:nativeview-tv-android`
  bridge (`NvTvKeyMapper`, `NvTvInputBridge`, `NvTvOverscanInsets`, `NvTvEnvironmentDetector`).

See the full guides in `docs/` (published at [nativeview.org/docs/modules/tv](https://nativeview.org/docs/modules/tv)):
[Overview](https://nativeview.org/docs/modules/tv),
[Getting Started](https://nativeview.org/docs/modules/tv/getting-started),
[Spatial Focus & Remote Input](https://nativeview.org/docs/modules/tv/navigation-and-input), and
[Platforms & Testing](https://nativeview.org/docs/modules/tv/testing-and-platforms).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
