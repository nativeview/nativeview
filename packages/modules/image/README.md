<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-image`

[![crates.io](https://img.shields.io/crates/v/nativeview-image.svg)](https://crates.io/crates/nativeview-image)
[![docs.rs](https://docs.rs/nativeview-image/badge.svg)](https://docs.rs/nativeview-image)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/image) · [API Reference](https://docs.rs/nativeview-image) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/image)

Image rendering, decoding, and bounded LRU caching for **Native View Engine**.

`nativeview-image` provides the `nv.image` scene table ([`Image`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=Image)), the zero-copy
`nv.res.image_src` flat resource ([`ImageSrc`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageSrc) / [`ImageSrcView`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageSrcView)), fit and sampling placement
helpers, quantized half-octave decode policy ([`IMAGE_CACHE_POLICY`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=IMAGE_CACHE_POLICY)), a thread-safe bounded
LRU [`ImageCache`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageCache) with pure-Rust streaming PNG decoding, pluggable
[`nativeview_resources::AssetSource`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=AssetSource) / [`nativeview_resources::ResourceDecoder`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=ResourceDecoder) chains,
off-UI HTTP and atomic disk caching (non-`wasm32`), and the `nv_image_cache_*` C ABI
([`c_api`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=c_api)).

Full app-developer guides live in `packages/modules/image/docs/` (`index.mdx`,
`getting-started.mdx`, `decoding-and-caching.mdx`, and `testing-and-platforms.mdx`).

## Quickstart

```rust
use nativeview_image::{
    encode_rgba_png, read_image_src, Image, ImageCache, ImageFit, ImageSrc, ImageSrcView,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rgba = [34u8, 102, 238, 255].repeat(4);
    let png = encode_rgba_png(2, 2, &rgba)?;

    let cache = ImageCache::new(32, 8 * 1024 * 1024);
    let key = cache.register_png_bytes(&png)?;
    let decoded = cache.get(&key).expect("cached image");
    assert_eq!((decoded.width(), decoded.height()), (2, 2));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        let src = ImageSrc::from("asset://images/hero.png");
        tx.edit::<Image>(n)
            .src(Some(&src))
            .alt("Hero banner")
            .fit(ImageFit::Contain)
            .intrinsic_width(Some(128))
            .intrinsic_height(Some(128));
        tx.commit_into(&mut changes);
        n
    };

    let row = store.try_row::<Image>(node).expect("image row");
    assert_eq!(
        read_image_src(&store, row.src()),
        Some(ImageSrcView::Url("asset://images/hero.png")),
    );
    Ok(())
}
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `https` | No | Enables synchronous `rustls` TLS for `https://` in [`StdHttpTransport`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=StdHttpTransport) (non-`wasm32`). |
| `layout` | No | Enables `layout_hooks::ImageMeasureHook` for intrinsic replaced-element sizing in `nativeview-layout`. |
| `c-api` | No | Exports `#[unsafe(no_mangle)]` `nv_image_cache_*` C ABI symbols in [`c_api`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=c_api) for native C++/Swift/Java/Dart hosts. Leave disabled in app dylibs. |

## Platform Summary

- **Web (`nativeview-image-web`)**: Void `<img>` with sanitized `src`, `alt`, CSS `object-fit`, and `image-rendering: pixelated`; browser decodes (`disk_cache`/`http_source` excluded on `wasm32`).
- **Skia (`nativeview-image-skia`)**: Pure-Rust PNG + `skia_safe::Codec` (JPEG, WebP, GIF, BMP, ICO) with per-presenter `SlabLru` `SkImage` cache.
- **Apple / SwiftUI (`nv::image_apple`, `NativeViewImageSwiftUI`)**: ImageIO `CGImageSource`, CoreGraphics, `NSURLSession` + `NSURLCache`.
- **Android / Compose (`io.github.nativeview.modules.image`)**: `ImageDecoder` / `BitmapFactory`, `HttpURLConnection`, `NvDiskImageCache`.
- **Windows / GTK4 / Qt / Flutter**: Native WIC/Direct2D, `GdkTexture`/`GtkPicture`, `QImage`/`QPainter`, and `dart:ui` codecs (`asset://`, `data:`, local `file://`, inline bytes).
- **Headless / Tests**: [`ImageCache`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageCache) in [`DecodeMode::Sync`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=DecodeMode%3A%3ASync) with pure-Rust PNG and `data:image/rgba` decoding.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
