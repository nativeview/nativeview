# `nativeview-system-env-web`

Thin browser `wasm32` leaf provider for `nativeview-system-env` implementing `SystemEnvBackend` and live `WebThemeWatcher` push delivery.

## Key Public API

- `WebSystemEnv` — reads `matchMedia` (`prefers-color-scheme`, `prefers-contrast`, `prefers-reduced-motion`, `prefers-reduced-transparency`), `devicePixelRatio`, `navigator.language`, and `Intl` timezone.
- `WebThemeWatcher` — subscribes to browser `matchMedia`, re-arming DPR, and `languagechange` events via a `thread_local!` listener slab (detached cleanly on `Drop`) and emits retained Direct-FFI events via `NvDirectEventSink` (or typed `SystemEnvEvent` observer callbacks).
- `theme_from_media_flags` — zero-allocation pure snapshot builder.

## Dependency Invariants

- Depends only on `nativeview-abi`, `nativeview-system-env`, `nativeview-host-services`, and `wasm-bindgen` on `wasm32`.
- Never depended on by `packages/core/*` or `packages/backends/*`.

## Verification

```bash
cargo test -p nativeview-system-env-web
```
