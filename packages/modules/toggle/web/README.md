<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-toggle-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-toggle-web.svg)](https://crates.io/crates/nativeview-toggle-web)
[![docs.rs](https://docs.rs/nativeview-toggle-web/badge.svg)](https://docs.rs/nativeview-toggle-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-toggle-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/toggle/web)

Web DOM & SSR adapter for `nativeview-toggle` (`WebTableSystem`).

- For standalone `nv.toggle` nodes (`!has_visual_children`), renders a native
  `<input type="checkbox" role="switch">` with `checked`, `disabled`, `aria-checked`,
  `aria-label`, `data-nv-toggle-checked`, live DOM `.checked`/`.disabled` IDL sync plus
  order-independent controlled snapback (post-dispatch microtask on `click` + synchronous
  `change`) on `wasm32`, and `@layer nv-base` styles (static base
  classes + hashed `--nv-toggle-tint` / `accent-color` rules that diff across dark/light SSR
  polarities) strictly below user `TypedStyle` (`@layer nv-s`).
- For composite switches that own visual children (such as `nativeview-ui::Switch`), leaves
  the element tag and children untouched while syncing ARIA and `data-nv-toggle-*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_toggle_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
