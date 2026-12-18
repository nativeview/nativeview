<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-checkbox-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-checkbox-web.svg)](https://crates.io/crates/nativeview-checkbox-web)
[![docs.rs](https://docs.rs/nativeview-checkbox-web/badge.svg)](https://docs.rs/nativeview-checkbox-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-checkbox-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/checkbox/web)

Web DOM & SSR adapter for `nativeview-checkbox` (`WebTableSystem`).

- For standalone `nv.checkbox` nodes (`!has_visual_children`), renders a native
  `<input type="checkbox">` with `checked` (only when `Checked`), `disabled`,
  `aria-checked="true|false|mixed"`, fallback `aria-label`, `data-nv-checkbox-state`, live DOM
  `.checked`/`.indeterminate`/`.disabled` IDL sync plus order-independent controlled snapback
  (post-dispatch microtask on `click` + synchronous `change`) on `wasm32`, and `@layer nv-base`
  styles (static base classes + hashed `--nv-checkbox-tint` /
  `accent-color` rules that diff across dark/light SSR polarities) strictly below user
  `TypedStyle` (`@layer nv-s`).
- For composite checkboxes that own visual children, leaves the element tag and children
  untouched while syncing ARIA and `data-nv-checkbox-*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_checkbox_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
