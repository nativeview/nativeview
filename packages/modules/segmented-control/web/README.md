<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-segmented-control-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-segmented-control-web.svg)](https://crates.io/crates/nativeview-segmented-control-web)
[![docs.rs](https://docs.rs/nativeview-segmented-control-web/badge.svg)](https://docs.rs/nativeview-segmented-control-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-segmented-control-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/segmented-control/web)

Web DOM & SSR adapter for `nativeview-segmented-control` (`WebTableSystem`).

- For standalone `nv.segmented_control` nodes (`!has_visual_children`), renders a semantic
  `<div class="nv nv-segmented-control" role="radiogroup">` (suppressing outer `tabindex` via
  `WebTableCaps::OWN_TABINDEX`) with `<button type="button" role="radio" aria-checked="true|false"
  tabindex="0|-1">` segment children, propagating `Interaction::focusable()` / `tab_index()`
  onto the single roving active `<button>`, in-place `wasm32` DOM patching & focus preservation,
  controlled pointer click and RTL-aware keyboard forwarding (`SegmentedControlEvent::Change`),
  and `@layer nv-base` light/dark `color-scheme` CSS strictly below `@layer nv-s`.
- For composite segmented controls that own visual children, leaves children untouched while
  syncing ARIA and `data-nv-segmented-control*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_segmented_control_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
