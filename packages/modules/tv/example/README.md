# `nativeview-tv` Standalone Showcase Examples

Interactive 10-foot showcases exercising `nativeview-tv` (`SpatialFocusEngine`, per-group LRU focus memory, modal focus trap, `TvOverscanInsets`, `map_web_tv_key`, and `GamepadRepeater`) across Desktop Skia and Web/WASM (`WebTvController`):

## Desktop Skia (Rust)

```bash
cargo run --manifest-path packages/modules/tv/example/Cargo.toml
cargo run --manifest-path packages/modules/tv/example/Cargo.toml -- --headless-smoke
cargo test --manifest-path packages/modules/tv/example/Cargo.toml
```

## Web / WASM (`nativeview-tv-web`)

Run live headless-Chrome browser verification:

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/tv/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

Build the standalone Web bundle:

```bash
wasm-pack build packages/modules/tv/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/tv/example/web/` with any static HTTP server and open `index.html`.
