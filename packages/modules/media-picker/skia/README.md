<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-media-picker-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-media-picker-skia.svg)](https://crates.io/crates/nativeview-media-picker-skia)
[![docs.rs](https://docs.rs/nativeview-media-picker-skia/badge.svg)](https://docs.rs/nativeview-media-picker-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-media-picker-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/media-picker/skia)

Skia leaf of `nativeview-media-picker`: renders the `nv.media_picker` table through
[`SkiaTableSystem`](https://docs.rs/nativeview-media-picker-skia/latest/nativeview_media_picker_skia/?search=SkiaTableSystem).

On CPU/GPU Skia desktop targets where no out-of-process OS photo grid exists, paints a crisp
rounded dropzone / embedded-picker surface (or invokes an optional app-provided painter for
simulated photo grids in showcases).

## Registration

```rust
let mut skia = nativeview_backend_skia::SkiaBackend::new();
nativeview_media_picker_skia::register(skia.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
