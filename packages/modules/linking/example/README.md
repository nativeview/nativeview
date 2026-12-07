# `nativeview-linking` Standalone Showcase Example

Interactive cross-platform showcase exercising `nativeview-linking` (`DirectLinkingClient` `NV_MOD_LINKING_SERVICE_ID = 0x0013`, single-source URL & scheme validation, `take_pending_url` deep-link inbox draining, and live `nv.link` `Link` table anchor rendering via `LinkWebSystem`) across pure-spec Skia desktop preview (`MemoryLinking`; OS `NativeLinking` is supplied by host shells such as `hosts/skia-shell`) and Web (`WebLinking` Direct-FFI + `<a href target rel>` DOM rendering).

## Run Desktop Skia Window (Pure-Spec Direct-FFI Preview)

```bash
cargo run --manifest-path packages/modules/linking/example/Cargo.toml
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/linking/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/linking/example/Cargo.toml -- --screenshot /tmp/linking-showcase.png
```

## Run Native Headless, SSR & Skia Verification

```bash
cargo test --manifest-path packages/modules/linking/example/Cargo.toml
```

## Run Live Browser (`wasm32`) Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/linking/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

```bash
wasm-pack build packages/modules/linking/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/linking/example/web/` with any static HTTP server and open `index.html`.
