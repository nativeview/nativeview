<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-haptics-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-haptics-web.svg)](https://crates.io/crates/nativeview-haptics-web)
[![docs.rs](https://docs.rs/nativeview-haptics-web/badge.svg)](https://docs.rs/nativeview-haptics-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-haptics-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/haptics/web)

Browser leaf of `nativeview-haptics` (`NV_MOD_HAPTICS_SERVICE_ID`):
- Generated `export_haptics_web_host!` binding (ADR-018) over `js/host.js`, which plays every
  impact, notification, selection, and interaction style as a single-sourced PWM
  `navigator.vibrate` pattern (`nv_haptics_web_policy.generated.js`).
- [`HapticWebSystem`](https://docs.rs/nativeview-haptics-web/latest/nativeview_haptics_web/?search=HapticWebSystem) (`WebTableSystem`): lazy, bounded-pool iOS Safari `<input type="checkbox"
  switch>` decoration overlay for trusted-tap haptics on iOS 17.4+/26.5+.

[`WebHaptics`](https://docs.rs/nativeview-haptics-web/latest/nativeview_haptics_web/?search=WebHaptics) is `WebHapticsHost` on `wasm32` and the shared in-memory
[`nativeview_haptics::MemoryHaptics`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=MemoryHaptics) elsewhere (native tests of web hosts). Both implement the
generated `HapticsBackend`, so hosts box it with `box_haptics_host_ops` and slot it as
`dyn HapticsBackend` directly.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
