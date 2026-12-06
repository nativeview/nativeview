# `nativeview-web-dom-bench`

Browser benchmark and edge-case probe for the web backend's live DOM sync (`WebBackend::commit` ->
`commit_live_dom`), driven over the Chrome DevTools Protocol by `run.mjs` (zero npm dependencies;
the CDP plumbing is shared with the web E2E suite in `hosts/web-shell/e2e/cdp.mjs`).

```bash
node packages/tools/web-dom-bench/run.mjs --check   # edge cases + 1 verified frame per scenario (dev profile)
node packages/tools/web-dom-bench/run.mjs           # 1k / 10k rows, `wasm-bench` profile
node packages/tools/web-dom-bench/run.mjs --sizes 1000 --frames 50 --out bench.json
```

- **Scenarios**: `idle` (empty commit), `text-one`, `text-all`, `class-all`, `aria-all`,
  `text-empty-toggle`, plus the initial mount. Every fourth row is a container with a leading text
  node before a child element. Each frame is prepared in Rust untimed; only the commit is timed
  (median, p95, and commit + forced style/layout). Every scenario is verified against the store.
- **Crossings**: the served wasm-bindgen glue is instrumented to count `getStringFromWasm0`
  (wasm -> JS string decodes), `passStringToWasm0` (JS -> wasm string copies) and every imported
  JS call per name, on frames separate from the timed ones.
- **Edge cases** (`nv_dom_sync_edge_cases`): own text empty <-> non-empty on leaves and containers,
  leaf <-> container, void tags, plugin inner HTML, SVG-namespace class, retag, node-slot reuse,
  attribute removal, external mutation, anchor-fallback exit, SSR hydration.

The crate is wasm32-only (`#![cfg(target_arch = "wasm32")]`); native builds compile an empty rlib.
