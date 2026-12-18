<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-toggle-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-toggle-skia.svg)](https://crates.io/crates/nativeview-toggle-skia)
[![docs.rs](https://docs.rs/nativeview-toggle-skia/badge.svg)](https://docs.rs/nativeview-toggle-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-toggle-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/toggle/skia)

Skia adapter for `nativeview-toggle` (`SkiaTableSystem`).

Paints a rounded capsule track + circular thumb inset by explicit `Layout` padding and
`Visual::border_width` when a [`Toggle`](https://docs.rs/nativeview-toggle-skia/latest/nativeview_toggle_skia/?search=Toggle) node has no visual children, honoring
`Interaction::disabled` without double-applying explicit `Visual::opacity`, and defers
(`return false`) when visual children exist so `nativeview-ui::Switch` renders its own
track/thumb children cleanly.

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_toggle_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
