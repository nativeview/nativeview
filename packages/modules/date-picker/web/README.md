<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-date-picker-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-date-picker-web.svg)](https://crates.io/crates/nativeview-date-picker-web)
[![docs.rs](https://docs.rs/nativeview-date-picker-web/badge.svg)](https://docs.rs/nativeview-date-picker-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-date-picker-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/date-picker/web)

Web DOM & SSR adapter for `nativeview-date-picker` (`WebTableSystem`).

- For standalone `nv.date_picker` nodes (`!has_visual_children`), renders a native
  `<input type="date">` with ISO-8601 `value`, `min`, and `max` attributes (omitted when `0`),
  `disabled`, fallback `aria-label`, `data-nv-date-picker=""`, live DOM `.value`/`.disabled`
  IDL sync plus controlled `change` forwarding (`DatePickerEvent::Change`) with immediate
  snapback on `wasm32`, and `@layer nv-base` styles (`.nv-date-picker`, `.nv-date-picker-dis`,
  and hashed `--nv-date-picker-tint` / `accent-color` rules) strictly below user `TypedStyle`
  (`@layer nv-s`).
- For composite date pickers that own visual children, leaves the element tag and children
  untouched while syncing ARIA and `data-nv-date-picker*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_date_picker_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
