<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-tv`

[![crates.io](https://img.shields.io/crates/v/nativeview-tv.svg)](https://crates.io/crates/nativeview-tv)
[![docs.rs](https://docs.rs/nativeview-tv/badge.svg)](https://docs.rs/nativeview-tv)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-tv) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/tv)

Spatial D-Pad / Gamepad focus navigation, TV remote key normalization, and title-safe
overscan geometry for [Native View Engine](https://docs.rs/nativeview).

`nativeview-tv` brings 10-foot living-room ergonomics to NativeView apps across Apple tvOS,
Android TV / Fire TV, Tizen, webOS, HbbTV, Xbox, PlayStation, and desktop hosts. Its
zero-allocation [`SpatialFocusEngine`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=SpatialFocusEngine) pairs geometric directional scoring with explicit
neighbor overrides, bounded per-group focus memory, modal focus traps, and auto-repeat
throttling.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Native View Engine Platform Host Integration" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Navigate focus across a 2D shelf, compute title-safe overscan insets, and normalize a TV
browser `KeyboardEvent`:

```rust
use nativeview_store::NodeId;
use nativeview_tv::{
    map_web_tv_key, FocusDirection, RemoteAction, SpatialFocusEngine, SpatialFocusNode,
    SpatialRect, TvOverscanInsets, WebKeyInput, WebTvPlatform,
};

let mut engine = SpatialFocusEngine::new();
let left = NodeId::from_raw(1).unwrap();
let right = NodeId::from_raw(2).unwrap();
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
```

## Feature Flags

| Feature | Enables |
| :--- | :--- |
| `runtime` *(default)* | `runtime_input::TvRuntimeInput` and `TvBackCallback` adapters for `SurfaceRuntime`. |

## Key Types & Modules

- [`spatial_focus`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=spatial_focus) ([`SpatialFocusEngine`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=SpatialFocusEngine), [`SpatialFocusNode`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=SpatialFocusNode), [`FocusOutcome`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=FocusOutcome)) —
  deterministic 2D spatial focus engine with group LRU memory and modal focus traps.
- [`spatial_policy`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=spatial_policy) ([`SpatialFocusPolicy`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=SpatialFocusPolicy), [`SpatialFocusOverrides`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=SpatialFocusOverrides)) — `FocusTraversalPolicy`
  decorator plugging spatial navigation into `nativeview-layout`.
- [`action`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=action) ([`RemoteAction`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=RemoteAction), [`FocusDirection`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=FocusDirection), [`DecimalDigit`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=DecimalDigit)) — dense `u8` remote action vocabulary.
- [`web_keys`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=web_keys) ([`map_web_tv_key`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=map_web_tv_key), [`WebTvPlatform`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=WebTvPlatform)) — zero-allocation TV browser key normalizer.
- [`gamepad`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=gamepad) ([`GamepadRepeater`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=GamepadRepeater), [`GamepadFrame`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=GamepadFrame)) — W3C standard-gamepad edge/repeat mapper.
- [`overscan`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=overscan) ([`TvOverscanInsets`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=TvOverscanInsets)) & [`geometry`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=geometry) ([`SpatialRect`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=SpatialRect), [`ScrollRegion`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=ScrollRegion)) —
  title-safe area and scroll-into-view geometry.
- [`throttle`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=throttle) ([`RepeatThrottle`](https://docs.rs/nativeview-tv/latest/nativeview_tv/?search=RepeatThrottle)) — fixed-table per-action auto-repeat rate limiter.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
