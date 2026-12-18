<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-select-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-select-web.svg)](https://crates.io/crates/nativeview-select-web)
[![docs.rs](https://docs.rs/nativeview-select-web/badge.svg)](https://docs.rs/nativeview-select-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-select-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/select/web)

Web DOM & SSR adapter for `nativeview-select` (`WebTableSystem`).

- For standalone `nv.select` nodes (`!has_visual_children`), renders a native `<select>` with
  `<option>` children (emitting a disabled hidden selected placeholder `<option>` when
  `selected_index < 0` or out of bounds), `disabled`, fallback `aria-label`, `data-nv-select=""`,
  live DOM `.selectedIndex`/`.disabled` IDL sync plus controlled `change` forwarding
  (`SelectEvent::Change`) with immediate snapback on `wasm32`, and `@layer nv-base` styles
  (`.nv-select`, `.nv-select-dis`, and hashed `--nv-select-tint` / `accent-color` rules)
  strictly below user `TypedStyle` (`@layer nv-s`).
- For composite selects that own visual children, leaves the element tag and children untouched
  while syncing ARIA and `data-nv-select*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_select_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
