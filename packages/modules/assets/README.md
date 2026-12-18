<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-assets`

[![crates.io](https://img.shields.io/crates/v/nativeview-assets.svg)](https://crates.io/crates/nativeview-assets)
[![docs.rs](https://docs.rs/nativeview-assets/badge.svg)](https://docs.rs/nativeview-assets)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/assets) · [API Reference](https://docs.rs/nativeview-assets) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/assets)

Read-only bundled application assets via `asset://<rel>` URIs across Apple, Linux, Windows,
Android, Web, and Flutter. [`BundleAssetSource`](https://docs.rs/nativeview-assets/latest/nativeview_assets/?search=BundleAssetSource) and [`BundleFontSource`](https://docs.rs/nativeview-assets/latest/nativeview_assets/?search=BundleFontSource) plug into
[`nativeview_resources::AssetSourceChain`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=AssetSourceChain) and [`nativeview_resources::FontSourceChain`](https://docs.rs/nativeview-resources/latest/nativeview_resources/?search=FontSourceChain), and
[`asset_web_url`](https://docs.rs/nativeview-assets/latest/nativeview_assets/?search=asset_web_url) maps the same URIs to document-base-relative `assets/<rel>` URLs for Web
hosts under one traversal-safe, 32 MiB-capped policy.

## Quickstart

```rust
use nativeview_assets::{asset_web_url, BundleAssetSource};
use nativeview_resources::{AssetError, AssetSource};

let dir = std::env::temp_dir().join(format!("nv_assets_doc_{}", std::process::id()));
std::fs::create_dir_all(dir.join("icons")).unwrap();
std::fs::write(dir.join("icons/logo.txt"), b"nativeview").unwrap();

let bundle = BundleAssetSource::from_dir(&dir);
let payload = bundle.load("asset://icons/logo.txt").unwrap().unwrap();
assert_eq!(&*payload.bytes, b"nativeview");
assert_eq!(bundle.load("asset://../secret.txt"), Some(Err(AssetError::PathTraversal)));
assert_eq!(asset_web_url("asset://icons/a b.png").unwrap().unwrap(), "assets/icons/a%20b.png");

let _ = std::fs::remove_dir_all(&dir);
```

## Platforms

- **macOS / iOS (`native` feature)**: `NSBundle` core (`Contents/Resources` on macOS `.app`,
  `<bundle>/assets` on iOS `.app`, `<exe dir>/assets` when unbundled).
- **Linux & Windows**: `<exe dir>/assets` via Rust `BundleAssetSource` and C++20 `file.hpp`.
- **Web (`wasm32`)**: `asset_web_url` maps to document-base-relative `assets/<rel>` fetched by
  the browser (`BundleAssetSource::load` validates paths then returns `AssetError::Unsupported`).
- **Android & Flutter**: Native leaves resolve `asset://` via `AssetManager` / `AssetBundle`
  using the same path policy and 32 MiB cap.

See the guides in `packages/modules/assets/docs/` (`index.mdx`, `getting-started.mdx`, and
`testing-and-platforms.mdx`) for setup, bundled fonts, headless testing, and platform details.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
