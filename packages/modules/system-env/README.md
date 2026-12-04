# `nativeview-system-env`

Standalone opt-in live system theme and locale capability module (`packages/modules/system-env`, **Capability Module layer**) with lock-free `ServiceSlots` dispatch, wire-free Direct-First C-ABI ops, and `TypedEventBus` bridge.

## Key Public API

- `NV_MOD_SYSTEM_ENV_SERVICE_ID`, `SystemEnvBackend`, `SystemEnvBridge`, `MemorySystemEnv`, `NativeSystemEnv`
- `ThemeSnapshot`, `ColorScheme`, `ContrastLevel`, `LocaleSnapshot`, `TextDirection`, `SystemEnvEvent`
- `parse_locale_tag`, `DirectSystemEnvClient`, `NvModSystemEnvHostOps`, `emit_system_env_theme_changed`, `decode_system_env_theme_changed`, `METHOD_GET_THEME`, `METHOD_GET_LOCALE`

```rust
use nativeview_system_env::{MemorySystemEnv, SystemEnvBackend};

let env = MemorySystemEnv::default();
let _theme = env.get_theme().unwrap();
let _locale = env.get_locale().unwrap();
```

## Dependency Invariants

- **Depends on**: `nativeview-abi`, `nativeview-host-services`.
- **Must NOT depend on**: `nv-backend-*`, `web-sys`, `skia-safe`, `dioxus*`, `serde_json`, or `hosts/*`.

## Verification

```bash
cargo test -p nativeview-system-env
```
