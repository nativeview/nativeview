# `web-auth` Showcase

Standalone interactive showcase exercising `nativeview-web-auth` on Skia desktop and Web/WASM.

## Desktop (Skia)

```bash
cargo run --manifest-path packages/modules/web-auth/example/Cargo.toml -- --headless-smoke
cargo run --manifest-path packages/modules/web-auth/example/Cargo.toml
```

## Web (WASM)

```bash
wasm-pack build packages/modules/web-auth/example --target web --out-dir web/pkg -- --features web
```

Serve `packages/modules/web-auth/example/web/` over HTTP on `127.0.0.1` and open `index.html`. Clicking **Sign in with Browser** opens the same-origin `callback.html` popup, which delivers the redirect callback via `window.opener.postMessage` and `BroadcastChannel`.
