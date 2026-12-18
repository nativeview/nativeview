<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-time-picker-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-time-picker-web.svg)](https://crates.io/crates/nativeview-time-picker-web)
[![docs.rs](https://docs.rs/nativeview-time-picker-web/badge.svg)](https://docs.rs/nativeview-time-picker-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-time-picker-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/time-picker/web)

Web DOM & SSR adapter for `nativeview-time-picker` (`WebTableSystem`).

- For standalone `nv.time_picker` nodes (`!has_visual_children`), renders a native
  `<input class="nv nv-time-picker" data-nv-time-picker="true" type="time">` with ISO-8601
  `value`, `min`, and `max` attributes (omitted when unset), `step` in seconds, `disabled`,
  fallback `aria-label`, live DOM `.value`/`.disabled` IDL sync, controlled `change` forwarding
  (`TimePickerEvent::Change`) with order-independent microtask + `change` snapback on `wasm32`,
  and `@layer nv-base` styles strictly below user `TypedStyle` (`@layer nv-s`).
- For composite time pickers that own visual children, leaves the element tag and children
  untouched while syncing ARIA and `data-nv-time-picker*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_time_picker_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
