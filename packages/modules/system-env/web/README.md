<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-system-env-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-system-env-web.svg)](https://crates.io/crates/nativeview-system-env-web)
[![docs.rs](https://docs.rs/nativeview-system-env-web/badge.svg)](https://docs.rs/nativeview-system-env-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-system-env-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/system-env/web)

Browser leaf of `nativeview-system-env` (`NV_MOD_SYSTEM_ENV_SERVICE_ID`): the generated
`export_system_env_web_host!` binding (ADR-018) over `js/host.js`, which reads `matchMedia`,
`devicePixelRatio`, a font-size probe, `navigator.language` and `Intl`, and watches them for
the retained `theme_changed` / `locale_changed` events.

[`WebSystemEnv`](https://docs.rs/nativeview-system-env-web/latest/nativeview_system_env_web/?search=WebSystemEnv) is `WebSystemEnvHost` on `wasm32` and the shared in-memory
[`nativeview_system_env::MemorySystemEnv`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=MemorySystemEnv) elsewhere (native tests of web hosts), so hosts name
one type and box it with [`web_system_env_host_ops`](https://docs.rs/nativeview-system-env-web/latest/nativeview_system_env_web/?search=web_system_env_host_ops). Event receivers subscribe with
`WebSystemEnvHost::subscribe(sink)` (Direct-FFI sinks) or [`observe`](https://docs.rs/nativeview-system-env-web/latest/nativeview_system_env_web/?search=observe) (typed callbacks); every
live subscription gets each event of the one JS host.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
