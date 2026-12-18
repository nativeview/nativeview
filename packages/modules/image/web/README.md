<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-image-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-image-web.svg)](https://crates.io/crates/nativeview-image-web)
[![docs.rs](https://docs.rs/nativeview-image-web/badge.svg)](https://docs.rs/nativeview-image-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-image-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/image/web)

Web DOM & SSR [`WebTableSystem`](https://docs.rs/nativeview-image-web/latest/nativeview_image_web/?search=WebTableSystem) leaf adapter for `nv.image` ([`ImageWebSystem`](https://docs.rs/nativeview-image-web/latest/nativeview_image_web/?search=ImageWebSystem)).

Renders [`nativeview_image::Image`](https://docs.rs/nativeview-image/latest/nativeview_image/?search=Image) nodes as void `<img>` elements with sanitized `src` / `alt`
attributes, optional opt-in `loading="lazy"` (always emitted before `src`), optional intrinsic
`width` / `height` HTML attributes, and content-addressed `object-fit` / `image-rendering` CSS
declarations. Bundled `asset://<rel>` sources map to document-base-relative `assets/<rel>` URLs
([`nativeview_assets::asset_web_url`](https://docs.rs/nativeview-assets/latest/nativeview_assets/?search=asset_web_url)) under the same path policy as every native leaf.

## Registration

```rust
let mut web = nativeview_backend_web::WebBackend::new();
web.table_registry_mut().register(nativeview_image_web::ImageWebSystem::new());
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
