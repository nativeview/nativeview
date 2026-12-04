# `nativeview-blur-web`

Thin Web (`nativeview-backend-web`) leaf adapter for `nativeview-blur` rendering CSS `backdrop-filter: blur(...)` surfaces.

## Role & API

- Exports `register_blur_web_system(registry: &mut WebTableRegistry)` implementing `WebTableSystem` for `BlurSurface`.

## Invariants

- Leaf backend adapter only; depends on `nativeview-blur` and `nativeview-backend-web` without leaking into core crates.
- Supports both SSR HTML/CSS generation and live WASM DOM patching.

## Verification

```bash
cargo test -p nativeview-blur-web
```
