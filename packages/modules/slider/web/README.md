<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-slider-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-slider-web.svg)](https://crates.io/crates/nativeview-slider-web)
[![docs.rs](https://docs.rs/nativeview-slider-web/badge.svg)](https://docs.rs/nativeview-slider-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-slider-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/slider/web)

Web DOM & SSR adapter for `nativeview-slider` (`WebTableSystem`).

- For standalone `nv.slider` nodes (`!has_visual_children`), renders a native
  `<input type="range">` with `min`, `max`, `step` (`"any"` when continuous or non-dividing so
  `max` stays reachable), `value`, `disabled`, `aria-orientation="vertical"` (when vertical),
  fallback `aria-label`, `data-nv-slider=""`, live DOM `.value`/`.disabled` IDL sync,
  controlled `input`/`change` forwarding (`SliderEvent::{Change, Commit}`) with drift snapback
  when Rust rejects or lacks a listener, `keydown` `preventDefault()` when Rust handles slider
  navigation keys, and `@layer nv-base` styles (`.nv-slider`, mutually exclusive `.nv-slider-h`
  / `.nv-slider-v`, `.nv-slider-dis`, and hashed `--nv-slider-tint` / `accent-color` rules)
  strictly below user `TypedStyle` (`@layer nv-s`).
- For composite sliders that own visual children, leaves the element tag and children untouched
  while syncing ARIA and `data-nv-slider*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_slider_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
