# `nativeview-storage` Standalone Showcase Example

Interactive cross-platform showcase exercising `nativeview-storage` (`StorageBackend` — crash-safe pure-Rust append-only WAL `NativeStorage` on Skia desktop, `BrowserStorage` over `window.localStorage` on Web/WASM, and `MemoryStorage` in headless tests):

- Scoped key-value persistence (`open`, `put`, `get`, `delete`, `scan_prefix`, atomic `commit_batch`, and WAL `compact`),
- Preset UTF-8 string keys (`theme_pref`, `draft_note`) and binary 4-byte little-endian `u32` counter (`counter_bytes`),
- Live key-count badge, sorted key listing, per-key inspector readout, reload, delete, compact, and namespace clear,
- Persistence verified across fresh app restarts (on-disk WAL recovery on desktop, `window.localStorage` unmount/remount in live headless Chrome).

## Run Desktop Skia Window (`NativeStorage` WAL)

```bash
cargo run --manifest-path packages/modules/storage/example/Cargo.toml
cargo run --manifest-path packages/modules/storage/example/Cargo.toml -- --data-dir /tmp/nv-storage-demo
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/storage/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/storage/example/Cargo.toml -- --screenshot /tmp/storage-showcase.png
```

## Run Native Headless & Skia Verification

```bash
cargo test --manifest-path packages/modules/storage/example/Cargo.toml
```

## Run Live Browser (`wasm32`) Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/storage/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

```bash
wasm-pack build packages/modules/storage/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/storage/example/web/` with any static HTTP server and open `index.html`.
