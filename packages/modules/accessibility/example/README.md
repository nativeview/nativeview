# `nativeview-accessibility` Standalone Showcase Example

Interactive showcase exercising `nativeview-accessibility` across Desktop Skia (`AccessKitTreeBridge`, incremental `ChangeSet` diffing, `TableSemantics`, `SetSemantics`, and epoch-guarded `ActionRequest` translation) and Web/WASM (`nativeview-accessibility-web` `TableSemanticsWebSystem` and `SetSemanticsWebSystem` over `WebBackend`):

- Live WAI-ARIA roles, labels, heading levels, disclosure `aria-expanded` / `aria-controls` / `aria-hidden`, and live-region politeness (`aria-live="polite"` / `"assertive"`),
- Sparse `TableSemantics` (`aria-rowcount`, `aria-colcount`, `aria-rowindex`, `aria-colindex`, `aria-sort`) and `SetSemantics` (`aria-posinset`, `aria-setsize`) synchronized to AccessKit and live DOM,
- Live `AccessKitTreeBridge` tree projection and `StoreEpoch` stale-action rejection audit.

## Run Desktop Skia Window

```bash
cargo run --manifest-path packages/modules/accessibility/example/Cargo.toml
```

## Run Headless Skia Smoke & Screenshot

```bash
cargo run --manifest-path packages/modules/accessibility/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/accessibility/example/Cargo.toml -- --screenshot /tmp/accessibility-showcase.png
```

## Run Native Headless & Skia Verification

```bash
cargo test --manifest-path packages/modules/accessibility/example/Cargo.toml
```

## Run Live Browser (`wasm32`) Verification

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/accessibility/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```

## Build Web Bundle

```bash
wasm-pack build packages/modules/accessibility/example --target web --out-dir web/pkg -- --features web
```

Then serve `packages/modules/accessibility/example/web/` with any static HTTP server and open `index.html`.
