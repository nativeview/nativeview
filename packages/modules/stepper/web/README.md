<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-stepper-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-stepper-web.svg)](https://crates.io/crates/nativeview-stepper-web)
[![docs.rs](https://docs.rs/nativeview-stepper-web/badge.svg)](https://docs.rs/nativeview-stepper-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-stepper-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/stepper/web)

Web DOM & SSR adapter for `nativeview-stepper` (`WebTableSystem`).

- For standalone `nv.stepper` nodes (`!has_visual_children`), renders a semantic
  `<div class="nv nv-stepper" role="group">` (suppressing outer `tabindex` via
  `WebTableCaps::OWN_TABINDEX`) containing two `<button type="button"
  data-nv-stepper-op="dec|inc">` children (`−` / `+`), with in-place DOM patching preserving
  focus on `wasm32`, per-button `disabled` at boundaries when `!wraps` (avoiding compounded
  double-dimming when the whole control is disabled), RTL-aware keyboard stepping, and
  `@layer nv-base` light/dark `color-scheme` CSS strictly below `@layer nv-s`.
- For composite steppers that own visual children, leaves children untouched while syncing
  ARIA and `data-nv-stepper*` attributes.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_stepper_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
