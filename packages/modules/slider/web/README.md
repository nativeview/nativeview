<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-slider-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-slider-web.svg)](https://crates.io/crates/nativeview-slider-web)
[![docs.rs](https://docs.rs/nativeview-slider-web/badge.svg)](https://docs.rs/nativeview-slider-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-slider-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/slider/web)

Web DOM & SSR adapter for `nativeview-slider` (`WebTableSystem`).

- For standalone `SliderStyle::Default` nodes (`!has_visual_children`), renders a native
  `<input type="range">` with `min`, `max`, `step` (honoring `snap_to_ticks` when
  `tick_count >= 2`, or `"any"` when continuous/non-dividing so `max` stays reachable), `value`,
  `disabled`, `aria-orientation="vertical"` (when vertical), fallback `aria-label`,
  `data-nv-slider*` attributes, live DOM `.value`/`.disabled` IDL sync, controlled
  `input`/`change` forwarding (`SliderEvent::{Change, Commit}`) with drift snapback, `keydown`
  `preventDefault()` when Rust handles slider navigation keys, and `@layer nv-base` styles
  strictly below `@layer nv-s`.
- For standalone `SliderStyle::Fluid` nodes (`!has_visual_children`), renders a thumbless
  rounded capsule slider (`<div role="slider" data-nv-slider-style="fluid">`) styled in
  `@layer nv-base` with press-expansion spring transition (`cubic-bezier(0.22,1.2,0.36,1)`),
  rubber-band edge overscroll (`SliderEvent::Stretch` with `0.0` on release), bidirectional
  `neutral_value` fill + anchor marker, tick dots (`tick_count >= 2`, `snap_to_ticks`), full
  ARIA + APG keyboard navigation, RTL, vertical orientation, disabled state, tint, and SSR.
- For composite sliders that own visual children, leaves the element tag and children untouched
  while syncing ARIA and `data-nv-slider*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_slider_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
