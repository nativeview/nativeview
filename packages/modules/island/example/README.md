# `nativeview-example-island-showcase`

Standalone Web/WASM and SSR showcase for `nativeview-island` and `nativeview-island-web`.

## What It Exercises

- External `Island` (`nv.island`) nodes rendered through `IslandWebSystem` with `with_frame0(...)` SSR markup, unadopted `<div data-nv-root id="..." data-nv-scope="..." data-nv-app="...">` mount roots, and live browser ES module loading (`mount_island`, `suspend`, `resume`, generation-bump `reset`, and `unmount`).
- In-tree `IslandRegion` (`nv.island.region`) boundaries rendered through `IslandRegionWebSystem` comparing eager `IslandTrigger::Load` against deferred `IslandTrigger::Interaction` (`pointerdown` / `focusin` / `keydown`) and bubbling `nv:island-hydrated` events.
- `IslandConfig::parse`, `effective_ws_url` percent-encoding, `island_storage_key` collision resistance, and `IslandState::transition` lifecycle rules.

## Verification

### Host SSR & Unit Tests

```bash
cargo test --manifest-path packages/modules/island/example/Cargo.toml
```

### Local Browser Preview (`web/index.html`)

Build the `wasm32` bundle into `web/pkg` and serve `web/` over HTTP:

```bash
wasm-pack build packages/modules/island/example --target web --out-dir web/pkg -- --features web
python3 -m http.server 8080 --directory packages/modules/island/example/web
```

### Live Headless Chrome Browser Test (`wasm32`)

```bash
CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="node $(pwd)/scripts/wasm-browser-test-runner.mjs" \
  cargo test --manifest-path packages/modules/island/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --test wasm_browser
```
