# `nativeview-system-env-web`

Browser leaf of `nativeview-system-env`: the generated `export_system_env_web_host!` binding
(ADR-018 in `docs/architecture.md`) over `js/host.js`.

## Key Public API

- `WebSystemEnvHost` (`wasm32`) — implements the generated `SystemEnvBackend` and the in-process
  `nativeview_system_env::SystemEnvBackend` (`ServiceSlots`); `WebSystemEnvHost::subscribe(sink)`
  delivers the retained `theme_changed` / `locale_changed` events to a Direct-FFI sink until the
  returned subscription drops (every live subscription gets each event).
- `observe(callback)` (`wasm32`) — the same events as typed `SystemEnvEvent` callbacks.
- `WebSystemEnv` — `WebSystemEnvHost` on `wasm32`, the shared `MemorySystemEnv` elsewhere (native
  tests of web hosts); `web_system_env_host_ops` boxes it into `NvModSystemEnvHostOps`.
- `js/host.js` — `// @ts-check` `HybridSystemEnvHost`: `matchMedia` color scheme / contrast /
  forced colors / reduced motion / reduced transparency, `devicePixelRatio` (re-armed
  `(resolution: <dpr>dppx)` query plus a `resize` fallback), a hidden font-size probe watched by a
  `ResizeObserver` (browser text zoom, Safari `-apple-system-body`), `navigator.language` +
  `Intl` (text direction from `Intl.Locale` text info), `languagechange`; `dispose()` removes all
  of it.

## Verification

```bash
cargo test -p nativeview-system-env-web
cargo test -p nativeview-codegen --test web_host_js_typecheck --test web_host_js_behavior --test hybrid_web_host_glue
```
