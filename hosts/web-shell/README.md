# Native View Engine — Web WASM Shell (`hosts/web-shell`)

Mounts any `native-view-engine` reactive app directly into browser DOM via `nativeview-backend-web` (`web-sys`) using the exact same `nativeview-abi` binary `NV02` frames and 64-byte `NvEvent` batches used by Skia and React Native Fabric.

## Architecture

1. **`ReactiveRuntimeApp`** (`nativeview_studio_workspace::create_surface(1)` by default, or `nativeview_example_kitchen_sink::create_surface(1)` via `?app=kitchen-sink`) reconciles `nativeview-view` views into a batched binary `CommandBuffer`.
2. **`WebBackend::mount_into(container)`** decodes the `CommandBuffer` and mutates real `web_sys::Element` nodes, applying Flexbox `LayoutProps` + `StyleProps` via `HtmlElement::style().set_css_text(...)`.
3. **Interactive DOM Events**: Table-scoped `EventSet` listeners (`InteractionEvent::Press`, `TextInputEvent::Change`, etc.) drive lazy `0 -> 1` / `1 -> 0` root DOM delegation via `SurfaceEventTracker`, pushing 64-byte `NvEvent`s into a shared `Rc<RefCell<EventBatchBuf>>` and triggering an immediate incremental re-render (`drain_events -> ReactiveRuntimeApp::dispatch_events -> commit_to`).
4. **2-Tier Hot Reload (`nv dev`, `dev` bundle only)**: `?dev` connects a browser `WebSocket` to `ws://<host>:8089` (`?ws=<url>` picks another endpoint) consuming binary `NV_HOT_PATCH` `nativeview_engine::HotPatchMsg` frames (text frames are ignored):
   - `SourceEdits`: Shows edited classes, texts and values in the running app, without a page reload.
   - `DylibReload`: Logs generation & build time and cleanly reloads the page.
   - `DevStatus`: Logs status and updates the top HUD badge.

## Prerequisites

- The toolchain `rust-toolchain.toml` pins (a nightly with `rust-src`, installed by rustup on first use)
- Node.js (used by `build.sh` to query `apps.json` and by `e2e/run.mjs`)
- Release builds additionally need binaryen `wasm-opt`. Function size sorting, JS snippet flattening/minification
  (`oxc`), per-file `xxh64` content hashing, and `.br`/`.gz` precompression are handled in pure Rust
  by `nativeview-web-pack` (no `npx`/terser or CLI `brotli` required). The release pipeline and its
  measured savings are documented in `docs/research/wasm-size/toolchain.md`; `pkg/<bundle>/dist/`
  contains precompressed `.br`/`.gz` files to serve.
  Release bundles keep panic messages and locations: a production panic logs
  `[NV Web Panic] panicked at <file>:<line>:<col>: <message>` (the hook is installed when the module
  is instantiated, in every bundle).

## Build & Run

```bash
# Release bundles: pkg/studio, pkg/kitchen-sink (one app each, production) and pkg/dev
# (both apps + NV_HOT_PATCH hot reload, pairing, popups, scene view, E2E probes)
./hosts/web-shell/build.sh

# Only some bundles, or the fast stable debug build (what `nv dev` and the E2E use)
./hosts/web-shell/build.sh kitchen-sink
./hosts/web-shell/build.sh --dev

# Serve locally (add `--release` for immutable caching, strong ETag/304, and .br/.gz negotiation)
cargo nv serve hosts/web-shell --release --port 8080
```

Open `http://127.0.0.1:8080` (studio) or `?app=kitchen-sink` in any modern browser; each loads its own
production bundle. `index.html` loads `pkg/dev` instead for `?dev` / `?ws=<url>` (hot reload) and
`?pair=...` (thin client), or any bundle via `?bundle=<studio|kitchen-sink|dev>`.

For live hot reload just run `cargo run -p nativeview-cli -- dev` and open the printed
`http://127.0.0.1:8088/` (`--web-port`). `nv dev` serves `hosts/web-shell` itself, rebuilds
`pkg/dev` on save, and redirects a bare `/` or `/?app=kitchen-sink` to the same URL plus
`ws=ws://<host>:<--port>`, so the dev bundle connects to the daemon with no flags to remember
(LAN clients get the host they used). Explicit `ws`, `dev`, `pair` or `bundle` parameters are
never rewritten.

## Caching

`build.sh` and `nv dev` both publish every bundle (release and `--dev`) atomically via `nativeview_web_pack::publish`: each build stages JS glue, WASM binary, `assets.manifest.json`, and bundle-local `assets/` inside its own exclusively created staging directory, moves it into the dedicated owned namespace `pkg/<bundle>/nv-bundles/<bundle-hash>/`, and swaps `pkg/<bundle>/manifest.json` as the final step. Publication never deletes unrelated files or prior generations so in-flight pages can finish loading JS, WASM, lazy chunks, and assets; reclaim expired generations separately via `nv-repo wasm collect pkg/<bundle>`:

```text
pkg/<bundle>/manifest.json                                                    {"js":"nv-bundles/<bundle-hash>/dist/nativeview_web_shell.<h>.js","wasm":"nv-bundles/<bundle-hash>/dist/nativeview_web_shell.<h>.wasm","hash":"<bundle-hash>","assets":"nv-bundles/<bundle-hash>/assets"}
pkg/<bundle>/nv-bundles/<bundle-hash>/assets.manifest.json                    canonical nativeview-web-pack schema v1 manifest (sizes, SRI hashes)
pkg/<bundle>/nv-bundles/<bundle-hash>/dist/nativeview_web_shell.<h>.js        single-file flattened JS glue (minified + .br/.gz in release builds, zero snippets/)
pkg/<bundle>/nv-bundles/<bundle-hash>/dist/nativeview_web_shell.<h>.wasm      WASM binary (wasm-opt + .br/.gz in release builds)
pkg/<bundle>/nv-bundles/<bundle-hash>/assets/**                               bundle-local static assets (present when the bundle declares `assetDirs`)
```

Each JS and WASM file carries its own `xxh64` content hash in its filename, and each published snapshot lives under its own immutable `nv-bundles/<bundle-hash>/` directory so readers always see either the complete previous bundle or the complete new bundle. `index.html` fetches `pkg/<bundle>/manifest.json` with `cache: "no-cache"` (always revalidated), then starts the wasm download in parallel with the glue import and compiles it while streaming. There is no `?v=` cache-buster.

Serve it like this in production:

| Path | `Cache-Control` |
| --- | --- |
| `pkg/<bundle>/nv-bundles/**` | `public, max-age=31536000, immutable` |
| `index.html`, `pair_client.mjs`, `pkg/<bundle>/manifest.json` | `public, max-age=0, must-revalidate` (revalidate with `ETag`) |

`pair_client.mjs` is loaded lazily by `index.html` when `?pair=` is set for live `nv pair` clients (keep `e2e/` out of production deploys; `e2e/ssr_demo.mjs` is E2E-only).

Serve the precompressed siblings instead of compressing per request: when `Accept-Encoding` lists
`br`, answer with `<file>.br` and `Content-Encoding: br`, else with `gzip` and `<file>.gz`, else the
file itself. Always send the original type (`application/wasm` for `.wasm`, which streaming
compilation requires, `application/javascript; charset=utf-8` for `.js`) and `Vary: Accept-Encoding`.
For example, nginx: `brotli_static on; gzip_static on;` plus a `location ~ ^/pkg/[^/]+/dist/` block
with the immutable header; Caddy: `file_server { precompressed br gzip }`; or test locally with
`cargo nv serve hosts/web-shell --release --port 8080`.

`nv dev` and the E2E server send `Cache-Control: no-store` for everything, and every `--dev` rebuild
publishes fresh hashed filenames in `pkg/<bundle>/dist/`, so the browser always loads the latest build.

## Budgets

Release bundles are checked against per-bundle brotli budgets (wasm + JS, override with
`WASM_BROTLI_BUDGET_{STUDIO,COUNTER,DEV}`) and print a size summary table. By default, exceeding a
budget logs a warning; set `WASM_BUDGET_STRICT=1` to fail `build.sh` when a budget is exceeded.

## Host Unit Tests & Headless Browser E2E

Both `nativeview-backend-web` and `nativeview-web-shell` run headlessly on the host via `WebDomMirror`, and `e2e/run.mjs` drives the real compiled WASM bundle in headless Chrome over CDP with zero npm dependencies:

```bash
cargo test --locked -p nativeview-backend-web -p nativeview-web-shell
cargo check --locked -p nativeview-web-shell --tests --target wasm32-unknown-unknown
node hosts/web-shell/e2e/run.mjs
```
