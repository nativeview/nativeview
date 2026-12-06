# `@nativeview/system-env`

Browser side of the NativeView System Environment module (`0x0014`, `impl = "host"`), generated
from `packages/modules/system-env/src/spec.rs` and backed by `@nativeview/host`:

- **Types** (`.`, `./web`): `HybridSystemEnvHost`, `HybridSystemEnvEvents` and
  `CreateSystemEnvHost`, the contract a browser host implements for the Rust
  `export_system_env_web_host!` binding (ADR-018).
- **Implementation** (`./host`, also re-exported from `./web`): `createSystemEnvHost`, the checked
  browser host (`matchMedia`, `devicePixelRatio`, font-size probe, `navigator.language` / `Intl`,
  live `themeChanged` / `localeChanged`) the Rust web leaf ships as a `wasm-bindgen` snippet,
  reusable by JS embedders.
