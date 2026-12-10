# `nativeview-splash-web`

Browser Direct-FFI leaf for `nativeview-splash`, bound via `export_splash_web_host!` to `js/host.js` on `wasm32` and `MemorySplash` on native targets.

## Exports

- `WebSplash` — Browser splash backend enforcing `SplashRules` on `wasm32` (type alias to `MemorySplash` elsewhere).
- `web_splash()` — Creates an `Arc<WebSplash>` instance.
- `web_splash_service()` — Wraps `web_splash()` into a `SplashService` for `ServiceSlots`.
- `web_splash_host_ops(splash)` — Boxes `WebSplash` into Direct-FFI `NvModSplashHostOps`.
