<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-system-env`

[![crates.io](https://img.shields.io/crates/v/nativeview-system-env.svg)](https://crates.io/crates/nativeview-system-env)
[![docs.rs](https://docs.rs/nativeview-system-env/badge.svg)](https://docs.rs/nativeview-system-env)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-system-env) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/system-env)

Live system theme ([`ThemeSnapshot`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=ThemeSnapshot)) and locale ([`LocaleSnapshot`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=LocaleSnapshot)) capability module
(`NV_MOD_SYSTEM_ENV_SERVICE_ID = 0x0014`) for [Native View Engine](https://docs.rs/nativeview).

`nativeview-system-env` provides a single-source hybrid spec (`src/spec.rs`) that exposes OS
appearance, contrast, reduced-motion, font scaling, accent color, locale, text direction, and
timezone through:
- Lock-free [`ServiceSlots`](https://docs.rs/nativeview-host-services/latest/nativeview_host_services/?search=ServiceSlots) dispatch (`SLOT_SYSTEM_ENV`).
- Wire-free Direct-First C-ABI ops ([`NvModSystemEnvHostOps`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=NvModSystemEnvHostOps) / [`DirectSystemEnvClient`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=DirectSystemEnvClient)).
- Zero-serialization typed updates with retained replay via [`SystemEnvBridge`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=SystemEnvBridge) and
  [`TypedEventBus`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=TypedEventBus).
- Pure-Rust POSIX/BCP-47 locale and Linux text-scale parsers ([`parse_locale_tag`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=parse_locale_tag),
  [`parse_linux_text_scale`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=parse_linux_text_scale)) plus deterministic [`MemorySystemEnv`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=MemorySystemEnv) for headless tests.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-platform-host-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-platform-host-light.svg">
  <img alt="Native View Engine Platform Host Integration" src="https://nativeview.org/assets/docs/module-platform-host-light.svg">
</picture>

## Quick Start

Publish and observe live system theme and locale snapshots through [`MemorySystemEnv`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=MemorySystemEnv) and
[`SystemEnvBridge`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=SystemEnvBridge):

```rust
use nativeview_host_services::TypedEventBus;
use nativeview_system_env::{
    parse_locale_tag, ColorScheme, MemorySystemEnv, SystemEnvBridge, TextDirection, ThemeSnapshot,
};

let env = MemorySystemEnv::new();
let bus = TypedEventBus::new();

// Update the in-memory theme and publish a retained snapshot onto the event bus.
let dark = ThemeSnapshot {
    color_scheme: Some(ColorScheme::Dark),
    reduced_motion: true,
    ..ThemeSnapshot::default()
};
env.set_theme_and_publish(&bus, dark);
assert_eq!(env.theme().color_scheme, Some(ColorScheme::Dark));

// Parse POSIX or BCP-47 locale identifiers into a normalized snapshot.
let locale = parse_locale_tag("ar_EG.UTF-8", Some("Africa/Cairo".into()), true);
assert_eq!(locale.tag, "ar-EG");
assert_eq!(locale.text_direction, TextDirection::Rtl);
```

## Feature Flags

| Feature | Enables |
| :--- | :--- |
| `spec` *(default)* | Pure-Rust ABI types, codecs, [`MemorySystemEnv`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=MemorySystemEnv), [`SystemEnvBridge`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=SystemEnvBridge), and parsers. |
| `native` | Links the canonical Apple/Win32/Linux OS cores and exposes `native::NativeSystemEnv`. |

## Key Types & Modules

- [`ThemeSnapshot`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=ThemeSnapshot) & [`RawThemeSnapshot`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=RawThemeSnapshot) — 12-byte `#[repr(C)]` POD theme/accessibility snapshot.
- [`LocaleSnapshot`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=LocaleSnapshot) & [`TextDirection`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=TextDirection) — normalized BCP-47 language/region, clock, and timezone info.
- [`SystemEnvBridge`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=SystemEnvBridge) & [`SystemEnvEvent`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=SystemEnvEvent) — zero-serialization [`TypedEventBus`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=TypedEventBus) publisher and subscriber helpers.
- [`MemorySystemEnv`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=MemorySystemEnv) — deterministic in-memory [`SystemEnvBackend`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=SystemEnvBackend) for tests and headless surfaces.
- [`spec`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=spec) — generated hybrid C-ABI contract, host ops table, and event codecs.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
