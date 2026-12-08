# `nativeview-assets` Standalone Showcase

Interactive Skia desktop and Web/WASM showcase exercising `nativeview-assets`:

- `asset://<rel>` URI validation (`strip_asset_scheme`, `asset_web_url`, percent-encoding spaces to `%20`, rejecting `..` traversal, backslashes, and embedded NUL bytes)
- `BundleAssetSource::from_dir` registered into `AssetSourceChain::global()` resolving bundled PNG and text assets on desktop with strict containment and size caps
- `Image` rendering `asset://` PNGs through `ImageSkiaSystem` on desktop and `ImageWebSystem` (`<img src="assets/...">`) on Web

## Run Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/assets/example/Cargo.toml
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/assets/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/assets/example/Cargo.toml -- --screenshot /tmp/nv-assets-showcase.png
```

## Run Native Unit & CPU-Skia Tests

```bash
cargo test --manifest-path packages/modules/assets/example/Cargo.toml
```

## Run Live Headless-Chrome Verification (`wasm32`)

```bash
cargo test --manifest-path packages/modules/assets/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser --no-run
WASM=$(ls -t packages/modules/assets/example/target/wasm32-unknown-unknown/debug/deps/wasm_browser-*.wasm | head -n 1)
node scripts/wasm-browser-test-runner.mjs "$WASM"
```

## Run Standalone macOS SwiftUI Showcase

```bash
cd packages/modules/assets/example/macos
swift test
swift run AssetsShowcaseApp
```
