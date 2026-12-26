<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-media-picker-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-media-picker-web.svg)](https://crates.io/crates/nativeview-media-picker-web)
[![docs.rs](https://docs.rs/nativeview-media-picker-web/badge.svg)](https://docs.rs/nativeview-media-picker-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-media-picker-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/media-picker/web)

Browser leaf of `nativeview-media-picker`:
- Generated `export_media_picker_web_host!` binding (ADR-018) over `js/host.js`, which opens the
  browser's file dialog and takes dropped files.
- [`MediaPickerWebSystem`](https://docs.rs/nativeview-media-picker-web/latest/nativeview_media_picker_web/?search=MediaPickerWebSystem), which renders the `nv.media_picker` table and bubbles
  [`MEDIA_PICKER_BIND_EVENT`](https://docs.rs/nativeview-media-picker-web/latest/nativeview_media_picker_web/?search=MEDIA_PICKER_BIND_EVENT) on connect, so that host binds the element as a drop and click area.

[`WebMediaPicker`](https://docs.rs/nativeview-media-picker-web/latest/nativeview_media_picker_web/?search=WebMediaPicker) is `WebMediaPickerHost` on `wasm32` and
[`nativeview_media_picker::MemoryMediaPicker`](https://docs.rs/nativeview-media-picker/latest/nativeview_media_picker/?search=MemoryMediaPicker) elsewhere: hosts create it with
[`web_media_picker`](https://docs.rs/nativeview-media-picker-web/latest/nativeview_media_picker_web/?search=web_media_picker), box it with [`web_media_picker_host_ops`](https://docs.rs/nativeview-media-picker-web/latest/nativeview_media_picker_web/?search=web_media_picker_host_ops), and route its events with
`subscribe_web_media_picker`.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
nativeview_media_picker_web::register(web.table_registry_mut());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
