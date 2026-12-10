# `nativeview-splash-skia`

Skia desktop Direct-FFI leaf for `nativeview-splash`.

## Exports

- `SkiaSplash` — Skia desktop splash backend (backed by `MemorySplash` until Slice 3 overlay rendering).
- `skia_splash()` — Creates an `Arc<SkiaSplash>` instance.
- `skia_splash_service()` — Wraps `skia_splash()` into a `SplashService` for `ServiceSlots`.
- `skia_splash_host_ops(splash)` — Boxes `SkiaSplash` into Direct-FFI `NvModSplashHostOps`.
