<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-image`

[![crates.io](https://img.shields.io/crates/v/nativeview-image.svg)](https://crates.io/crates/nativeview-image)
[![docs.rs](https://docs.rs/nativeview-image/badge.svg)](https://docs.rs/nativeview-image)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-image) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/image)

Standalone image capability module for **Native View Engine**.

`nativeview-image` brings together the `nv.image` scene table ([`Image`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=Image)), the zero-copy
`nv.res.image_src` flat resource ([`ImageSrc`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageSrc) / [`ImageSrcView`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageSrcView)), quantized decode policy
([`IMAGE_CACHE_POLICY`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=IMAGE_CACHE_POLICY)), a thread-safe bounded LRU [`ImageCache`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageCache) with a pure-Rust streaming
downscaling PNG decoder and `data:`/`file://` loaders, pluggable
[`nativeview_resources::AssetSource`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=AssetSource) and [`nativeview_resources::ResourceDecoder`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=ResourceDecoder) chains, and
the `nv_image_cache_*` C ABI ([`c_api`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=c_api)) shared with Apple, GTK, Qt, Windows, Android, and
Flutter hosts.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/backends-pipeline-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
  <img alt="Native View Engine Backends Pipeline" src="https://nativeview.org/assets/docs/backends-pipeline-light.svg">
</picture>

## Quick Start

Encode or decode a PNG and store it in an [`ImageCache`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageCache):

```rust
use nativeview_image::{encode_rgba_png, ImageCache};

// Encode a 2x2 opaque blue RGBA image into a PNG byte stream.
let rgba = [0x22u8, 0x66, 0xEE, 0xFF].repeat(4);
let png = encode_rgba_png(2, 2, &rgba).unwrap();

let cache = ImageCache::new(32, 8 * 1024 * 1024);
let key = cache.register_png_bytes(&png).unwrap();
let decoded = cache.get(&key).expect("cached image");
assert_eq!((decoded.width(), decoded.height()), (2, 2));
assert_eq!(decoded.pixel_clamped(0, 0).b, 0xEE);
```

Store image metadata directly in a [`nativeview_store::NodeStore`](https://docs.rs/nativeview-store/latest/nativeview_store/?search=NodeStore) using the 7-word [`Image`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=Image)
table and read back [`ImageSrc`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageSrc) with zero allocations:

```rust
use nativeview_image::{read_image_src, Image, ImageFit, ImageSrc, ImageSrcView};
use nativeview_store::{ChangeSet, NodeId, NodeStore};

let mut store = NodeStore::new();
let mut changes = ChangeSet::default();
let node = {
    let mut tx = store.tx();
    let n = tx.create();
    tx.set_children(NodeId::ROOT, &[n]);
    let src = ImageSrc::from("https://nativeview.org/assets/docs/logo.svg");
    tx.edit::<Image>(n)
        .src(Some(&src))
        .alt("Native View logo")
        .fit(ImageFit::Contain)
        .intrinsic_width(Some(128))
        .intrinsic_height(Some(128));
    tx.commit_into(&mut changes);
    n
};

let row = store.try_row::<Image>(node).unwrap();
assert_eq!(row.alt(), "Native View logo");
assert_eq!(
    read_image_src(&store, row.src()),
    Some(ImageSrcView::Url("https://nativeview.org/assets/docs/logo.svg")),
);
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `c-api` | No | Exports `#[unsafe(no_mangle)]` `nv_image_cache_*` C ABI symbols in [`c_api`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=c_api) for native C++/Swift/Java/Dart hosts. Leave disabled in app dylibs. |
| `layout` | No | Enables `layout_hooks::ImageMeasureHook` for intrinsic replaced-element sizing in `nativeview-layout`. |

## Key Types & Modules

- [`table`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=table) — [`Image`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=Image) (`nv.image`) word table, [`ImageSrc`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageSrc) / [`ImageSrcView`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageSrcView) flat resource,
  and [`read_image_src`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=read_image_src).
- [`cache`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=cache) — [`ImageCache`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageCache), [`DecodedImage`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=DecodedImage), [`ImageSlotHandle`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageSlotHandle), [`ImageLookup`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageLookup),
  [`DecodeMode`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=DecodeMode), pure-Rust streaming PNG encoder/decoder, and `data:`/`file://` URI decoding.
- [`loader`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=loader) — Pluggable [`image_decoders`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=image_decoders) chain, [`PngResourceDecoder`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=PngResourceDecoder),
  [`DataUriAssetSource`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=DataUriAssetSource), and [`RegisteredBytesAssetSource`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=RegisteredBytesAssetSource).
- [`policy`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=policy) — Shared [`IMAGE_CACHE_POLICY`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=IMAGE_CACHE_POLICY), quantized [`IMAGE_DECODE_BUCKETS`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=IMAGE_DECODE_BUCKETS), and bucket
  selection math.
- [`c_api`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=c_api) — Inbound `nv_image_cache_*` C ABI policy engine ([`c_api::NvImageCache`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=c_api%3A%3ANvImageCache)) for
  native platform hosts.
- [`drag`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=drag) — [`ImageDragContributor`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=ImageDragContributor) for dragging URL-backed or `alt`-text image nodes.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
