<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-media-picker-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-media-picker-web.svg)](https://crates.io/crates/nativeview-media-picker-web)
[![docs.rs](https://docs.rs/nativeview-media-picker-web/badge.svg)](https://docs.rs/nativeview-media-picker-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-media-picker-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/media-picker/web)

Web leaf of `nativeview-media-picker`: renders the `nv.media_picker` table through
[`WebTableSystem`](https://docs.rs/nativeview-media-picker-web/latest/nativeview_media_picker_web/?search=WebTableSystem), emitting SSR attributes and bubbling [`MEDIA_PICKER_BIND_EVENT`](https://docs.rs/nativeview-media-picker-web/latest/nativeview_media_picker_web/?search=MEDIA_PICKER_BIND_EVENT) on
connect so `js/host.js` binds the interactive inline dropzone / embedded picker grid.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_media_picker_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
