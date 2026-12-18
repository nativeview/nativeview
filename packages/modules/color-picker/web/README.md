<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-color-picker-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-color-picker-web.svg)](https://crates.io/crates/nativeview-color-picker-web)
[![docs.rs](https://docs.rs/nativeview-color-picker-web/badge.svg)](https://docs.rs/nativeview-color-picker-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-color-picker-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/color-picker/web)

Web DOM & SSR adapter for `nativeview-color-picker` (`WebTableSystem`).

- For standalone `nv.color_picker` nodes (`!has_visual_children`), renders a native
  `<input class="nv nv-color-picker" type="color" value="#rrggbb">` with `disabled`, fallback
  `aria-label`, `data-nv-color-picker=""`, live DOM `.value`/`.disabled` IDL sync, controlled
  `input` (`ColorPickerEvent::Change`) + `change` (`ColorPickerEvent::Commit`) forwarding with
  microtask/change snapback on `wasm32`, and `@layer nv-base` styles strictly below user
  `TypedStyle` (`@layer nv-s`).
- For composite color pickers that own visual children, leaves the element tag and children
  untouched while syncing ARIA and `data-nv-color-picker*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_color_picker_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
