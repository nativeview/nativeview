<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-haptics`

[![crates.io](https://img.shields.io/crates/v/nativeview-haptics.svg)](https://crates.io/crates/nativeview-haptics)
[![docs.rs](https://docs.rs/nativeview-haptics/badge.svg)](https://docs.rs/nativeview-haptics)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-haptics) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/haptics)

Cross-platform tactile haptic feedback capability for **Native View Engine**.

`nativeview-haptics` provides both **imperative** haptic playback (lock-free
[`ServiceSlots`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=ServiceSlots) dispatch, wire-free Direct-FFI C-ABI
[`DirectHapticsClient`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=DirectHapticsClient) / [`NvModHapticsHostOps`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=NvModHapticsHostOps), deterministic [`MemoryHaptics`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=MemoryHaptics), and opt-in
OS `NativeHaptics`) and **declarative** node haptics via a compact 1-word sparse [`Haptic`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=Haptic)
(`nv.haptic`) table dispatched pre-event with zero heap allocations.

Most applications access haptics through the [`nativeview`](https://crates.io/crates/nativeview)
umbrella crate (`features = ["ui"]`), or depend on `nativeview-haptics` directly when building
custom hosts or platform adapters.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Platform Host Capability Architecture" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Record and assert haptic triggers deterministically with [`MemoryHaptics`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=MemoryHaptics), or pack multi-trigger
declarative haptics into a single 4-byte [`HapticValue`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=HapticValue):

```rust
use nativeview_haptics::{
    HapticTrigger, HapticValue, HapticsBackend, ImpactStyle, MemoryHaptics, PressHaptic,
    RecordedHaptic,
};

let haptics = MemoryHaptics::new();
PressHaptic::Impact(ImpactStyle::Medium).play_on(&haptics).expect("impact");
haptics.selection().expect("selection");

assert_eq!(
    haptics.log(),
    vec![
        RecordedHaptic::Impact(ImpactStyle::Medium),
        RecordedHaptic::Selection,
    ],
);

// Pack up to four interaction triggers into one 4-byte `nv.haptic` word:
let row = HapticValue::single(HapticTrigger::PressActivate, PressHaptic::Selection)
    .with_trigger(HapticTrigger::LongPress, Some(PressHaptic::LongPress));
assert_eq!(row.trigger(HapticTrigger::PressActivate), Some(PressHaptic::Selection));
assert_eq!(row.trigger(HapticTrigger::LongPress), Some(PressHaptic::LongPress));
```

## Feature Flags

| Feature | Default | Enables |
| :--- | :---: | :--- |
| `spec` | Yes | C-ABI spec types, [`HapticsBackend`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=HapticsBackend), [`DirectHapticsClient`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=DirectHapticsClient), [`Haptic`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=Haptic) table, [`MemoryHaptics`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=MemoryHaptics) |
| `native` | No | OS-native `native::NativeHaptics` (macOS/iOS Core Haptics / AppKit, Windows `SimpleHapticsController`) |
| `runtime` | No | `press::HapticPressInterceptor` and `press::install_haptics_runtime` for `SurfaceRuntime` |
| `view` | No | Declarative `view_ext::NodeHapticExt` (`.haptic(...)`, `.haptic_on(...)`) for `nativeview-view` |

## Key Types

- [`HapticsBackend`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=HapticsBackend) / [`DirectHapticsClient`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=DirectHapticsClient) — Core playback trait and Direct-FFI client (`NV_MOD_HAPTICS_SERVICE_ID`).
- [`MemoryHaptics`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=MemoryHaptics) / [`RecordedHaptic`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=RecordedHaptic) — Deterministic in-memory backend for headless tests.
- [`Haptic`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=Haptic) / [`HapticValue`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=HapticValue) / [`PressHaptic`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=PressHaptic) / [`HapticTrigger`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=HapticTrigger) — 1-word sparse declarative haptics table.
- [`dispatch_haptic_event`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=dispatch_haptic_event) — Zero-allocation pre-dispatch rule shared across all platform hosts.
- [`policy`](https://docs.rs/nativeview-haptics/latest/nativeview_haptics/?search=policy) — Single-source web PWM vibration timing patterns (`HAPTICS_WEB_POLICY`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
