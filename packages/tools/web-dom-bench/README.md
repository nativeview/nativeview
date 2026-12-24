# `nativeview-web-dom-bench`

Browser benchmark and edge-case probe for the web backend's live DOM sync (`WebBackend::commit` ->
`commit_live_dom`), driven over the Chrome DevTools Protocol by `run.mjs` (zero npm dependencies;
the CDP plumbing is shared with the web E2E suite in `hosts/web-shell/e2e/cdp.mjs`).

```bash
node packages/tools/web-dom-bench/run.mjs --check   # edge cases + 2 measured frames per scenario (dev profile)
node packages/tools/web-dom-bench/run.mjs           # 1k / 10k rows, `wasm-bench` profile
node packages/tools/web-dom-bench/run.mjs --sizes 1000 --frames 50 --out bench.json
node packages/tools/web-dom-bench/run.mjs --styled --sizes 1000 --cpu 20 --frames 30
node packages/tools/web-dom-bench/run.mjs --icons --sizes 120 --cpu 20 --frames 30
```

- **Scenarios**: `idle` (empty commit), `text-one`, `text-all`, `class-all`, `aria-all`,
  `text-empty-toggle`, `custom-classes` and the initial mount. The custom element scenario swaps
  half of a 256-token list on one row. Every fourth row is a container with a leading text
  node before a child element. Each frame is prepared in Rust untimed; only the commit is timed
  (median, p95, and commit + forced style/layout); default mounts are sampled 5 times after 2 warmups.
- `--styled` measures fresh mounts of rows with different text and identical layout, background,
  typography, cursor and plugin attributes. Both mount-only scenarios report median and p95
  commit time across `--frames` measured mounts after two warmups.
- `--icons` measures fresh mounts of one four-path SVG picture at alternating tints.
  `--sizes` sets icon counts and `--frames` sets measured mounts after two warmups.
  `--cpu` sets Chrome's CPU slowdown factor. A separate counted mount records bytes
  decoded from Wasm and actual `innerHTML` setter calls. `--check` requires one parse
  for 64 icons.
- **Oracle**: after each scenario and for edge cases that project only store state, the mounted tree is compared with
  `WebBackend::render_ssr` of the same store (the single source of core and plugin attributes),
  parsed into an inert document: per `data-nv-id`, the namespace, local name, full attribute set and values
  (`class` as a token set, `style` by its CSSOM serialization), own text, child order and
  the full subtree of each plugin that emits inner HTML.
- **Crossings**: counting runs load an instrumented copy of the wasm-bindgen glue (`counted/`)
  that counts `getStringFromWasm0` (wasm -> JS string decodes), `passStringToWasm0` (JS -> wasm
  string copies) and every imported JS call per name; timed runs load the untouched glue.
- **Edge cases** (`nv_dom_sync_edge_cases`): own text empty <-> non-empty on leaves and containers,
  leaf <-> container, void tags, plugin inner HTML, SVG-namespace class, retag, node-slot reuse,
  attribute removal, external mutation, anchor-fallback exit, SSR hydration, `Interaction`
  attribute transitions, compositor fast lane followed by a full sync, plugin-driven retags.
  Direct DOM checks cover custom element callbacks, component-owned classes, large token
  changes, scoped SVG references across simultaneous surfaces, hydrated roots,
  namespace mismatches and server-only plugin content.
- Run `--check` for changes to the web backend, `modules/*/web`, and this crate. It is part of the
  `web-e2e` suite of `scripts/check-all.sh`.

The crate is wasm32-only (`#![cfg(target_arch = "wasm32")]`); native builds compile an empty rlib.
