# `nativeview-share` Showcase

Standalone interactive showcase exercising `nativeview-share` over Direct-FFI on Skia desktop and Web/WASM (`navigator.share` / `navigator.canShare`).

## Features Demonstrated

- Live `can_share()` availability probing and status badge.
- Presets covering combined text + URL, `mailto:` URL + subject, text-only sharing, and invalid URL validation (`javascript:` rejection).
- Async `share(payload)` invocation with live outcome display (`Completed`, `Dismissed`, `Unsupported`, `PermissionDenied`, `ValidationError`).
- Light and Dark theme switching.

## Running

```bash
# Headless CPU-Skia smoke test
cargo run --manifest-path packages/modules/share/example/Cargo.toml -- --smoke

# Live Skia desktop window
cargo run --manifest-path packages/modules/share/example/Cargo.toml

# Build Web/WASM bundle
cargo build --manifest-path packages/modules/share/example/Cargo.toml \
  --target wasm32-unknown-unknown --features web --lib
```
