# `nativeview-assets`

Standalone `asset://<rel>` bundled-resource capability module (`packages/modules/assets`, **Capability Module layer**): one path policy for application-bundled files on every platform.

## Key Public API

- `BundleAssetSource` (`AssetSource` named `"bundle"`), `register_bundle_assets()` (registers it in `AssetSourceChain::global()`), `bundle_asset_root()`
- `asset_web_url(uri)` / `WEB_ASSET_BASE` (`asset://<rel>` → document-base-relative `assets/<rel>`)
- `strip_asset_scheme`, `ASSET_SCHEME`, `asset_status_result`, `NV_ASSET_STATUS_NAMES`

```rust
use nativeview_assets::asset_web_url;

assert_eq!(asset_web_url("asset://icons/a b.png").unwrap().unwrap(), "assets/icons/a%20b.png");
assert!(asset_web_url("asset://../secret").unwrap().is_err());
```

## Platform cores

| Platform | Root / resolution | Consumer |
| --- | --- | --- |
| macOS, iOS | `apple/Sources/NativeViewAssetsAppleCore` + header-only `cxx/include/nv/assets/nv_asset_apple.h`: an `.app`'s macOS `Contents/Resources` / iOS `<bundle>/assets` (never Info.plist, the executable, or signatures), else `<exe dir>/assets` (`native` feature) | `hosts/skia-shell` (`register_bundle_assets`), Apple image leaf (`nv_apple_image_decoder.m`, AppKit/UIKit/SwiftUI) |
| Linux, Windows | `<exe dir>/assets` via `read_contained_file` | `hosts/skia-shell` |
| Android | `AssetManager` in the image leaf (`NvAssetPath.java` mirrors the policy + 32 MiB cap) | Android/Compose image leaves |
| Web | `asset_web_url` → `assets/<rel>` fetched by the browser | `nativeview-image-web` (`<img src>`, SSR + DOM) |

Every resolver: strict percent-decoding, rejection of `..`/`.`/absolute/`\`/NUL/drive paths, symlink containment, regular files only, `DEFAULT_MAX_ASSET_BYTES` cap. Parity is enforced by `tests/fixtures/relative_paths.tsv`, replayed by the Rust, Swift, and Android Java suites.

## Dependency Invariants

- **Depends on**: `nativeview-resources`, `nativeview-store`.
- **Must NOT depend on**: `nv-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-assets
(cd packages/modules/assets && swift test)
cargo check --target wasm32-unknown-unknown -p nativeview-assets -p nativeview-image-web
```
