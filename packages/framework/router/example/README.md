# Workspace (`nativeview-router` example)

A document workspace whose whole shareable state is in its address: a frame per project, pages inside of it, two panes side by side, tabs, a selection, and notes that ask before they get lost.

- `src/routes.rs` declares the address.
- `src/app.rs` holds the views. Each reads and writes the part of the address it shows.
- `src/web_mount.rs` mounts the app with the browser's history.

## Run

```bash
# Skia desktop window
cargo run --manifest-path packages/framework/router/example/Cargo.toml
# Its first frame as a file, without a window
cargo run --manifest-path packages/framework/router/example/Cargo.toml -- --screenshot workspace.png

# Web: build, then serve web/ so that every path below /app returns index.html
cargo build --manifest-path packages/framework/router/example/Cargo.toml \
  --lib --target wasm32-unknown-unknown --features web
cargo run -p nativeview-repo-tools --features web-pack -- wasm bindgen \
  packages/framework/router/example/target/wasm32-unknown-unknown/debug/nativeview_router_workspace.wasm \
  --out-dir packages/framework/router/example/web/pkg
```

## Test

```bash
# Headless Chrome with trusted input on the built page (ONLY=<part of a name> runs some)
node packages/framework/router/example/web/e2e.mjs
```
