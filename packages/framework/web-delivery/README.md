<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-web-delivery`

[![crates.io](https://img.shields.io/crates/v/nativeview-web-delivery.svg)](https://crates.io/crates/nativeview-web-delivery)
[![docs.rs](https://docs.rs/nativeview-web-delivery/badge.svg)](https://docs.rs/nativeview-web-delivery)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-web-delivery) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/web-delivery)

Web asset metadata and delivery policy shared by SSR, the asset packer, and `nv serve`.

`nativeview-web-delivery` holds the one description of a packed web bundle that every HTML
producer reads, so streaming SSR (`nativeview-ssr`), the asset packer (`nativeview-web-pack`),
and the CLI emit the same tags and headers:

- [`manifest::AssetManifest`](https://docs.rs/nativeview-web-delivery/latest/nativeview_web_delivery/?search=manifest%3A%3AAssetManifest) (`assets.manifest.json`): content-hashed entry, chunks, `.wasm`,
  static assets, compression dictionaries, and fonts, with `<script>` / preload tag generation,
  RFC 8288 `Link` Early Hints, and brotli size budgets.
- [`boot_plan`](https://docs.rs/nativeview-web-delivery/latest/nativeview_web_delivery/?search=boot_plan): the web boot plan (`preconnect`, `modulepreload`, early-start fetches,
  speculation rules, and island hydration assets).
- [`font`](https://docs.rs/nativeview-web-delivery/latest/nativeview_web_delivery/?search=font): web font delivery (inlined critical `.woff2` or external files) and `@font-face` CSS.

**Rust-only crate:** `nativeview-web-delivery` is build-time and SSR asset delivery policy
shared internally by Rust web tooling (`nativeview-ssr`, `nativeview-web-pack`, `nv serve`)
and does not ship Swift, Kotlin, Dart, C++, or TypeScript client bindings. See
[Web WASM & SSR Host](https://nativeview.org/docs/hosts/web-wasm-ssr) and
[TypeScript SDK](https://nativeview.org/docs/sdks/typescript).

```rust
use nativeview_web_delivery::manifest::{resolve_asset_url, AssetManifest, AssetRecord};

let manifest = AssetManifest::new(AssetRecord {
    path: "assets/app.a1b2c3d4e5f6.js".to_owned(),
    hash: "a1b2c3d4e5f6".to_owned(),
    raw_bytes: 48_000,
    gz_bytes: None,
    br_bytes: Some(12_000),
    integrity: None,
});
assert_eq!(manifest.entry_url("/docs/"), "/docs/assets/app.a1b2c3d4e5f6.js");
assert_eq!(
    manifest.entry_script_tag("/"),
    r#"<script type="module" src="/assets/app.a1b2c3d4e5f6.js"></script>"#
);
assert_eq!(manifest.check_brotli_budget(16_000), Ok(12_000));
assert_eq!(resolve_asset_url("./", "/assets/app.wasm"), "./assets/app.wasm");
```

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
