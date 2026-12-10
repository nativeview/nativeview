<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-system-env`

[![crates.io](https://img.shields.io/crates/v/nativeview-system-env.svg)](https://crates.io/crates/nativeview-system-env)
[![docs.rs](https://docs.rs/nativeview-system-env/badge.svg)](https://docs.rs/nativeview-system-env)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/system-env) · [API Reference](https://docs.rs/nativeview-system-env) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/system-env)

Live system theme ([`ThemeSnapshot`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=ThemeSnapshot)), accessibility, display scaling, and locale
([`LocaleSnapshot`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=LocaleSnapshot)) capability module for [Native View Engine](https://docs.rs/nativeview).

Query OS appearance (light/dark), contrast, reduced motion, reduced transparency, accent color,
typography scale, display backing scale, BCP-47 locale, text direction, 24-hour clock, and
timezone, and observe live retained updates across Apple (macOS/iOS/watchOS), Android, Web
(`nativeview-system-env-web`), Windows, Linux (XDG Portal / GTK4 / Qt6), Dart/Flutter, and
headless [`MemorySystemEnv`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=MemorySystemEnv) tests.

Full guides live in `packages/modules/system-env/docs/` (installation, `view!` / `TypedStyle`
recipes, `wasm32` wiring, threading, and platform nuances).

## Quick Start

```rust
use nativeview_host_services::TypedEventBus;
use nativeview_system_env::{
    parse_locale_tag, ColorScheme, ContrastLevel, MemorySystemEnv, SystemEnvBridge,
    TextDirection, ThemeSnapshot,
};

let env = MemorySystemEnv::new();
let bus = TypedEventBus::new();

let dark = ThemeSnapshot {
    color_scheme: Some(ColorScheme::Dark),
    contrast: ContrastLevel::High,
    reduced_motion: true,
    font_scale_x1000: 1250,
    ..ThemeSnapshot::default()
};
env.set_theme_and_publish(&bus, dark);
assert_eq!(env.theme().color_scheme, Some(ColorScheme::Dark));
assert_eq!(env.theme().font_scale(), 1.25);

let locale = parse_locale_tag("ar_EG.UTF-8", Some("Africa/Cairo".into()), true);
assert_eq!(locale.tag, "ar-EG");
assert_eq!(locale.text_direction, TextDirection::Rtl);
```

## Feature Flags

| Feature | Enables |
| :--- | :--- |
| `spec` *(default)* | Pure-Rust ABI types, codecs, [`DirectSystemEnvClient`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=DirectSystemEnvClient), [`SystemEnvService`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=SystemEnvService), [`SystemEnvBridge`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=SystemEnvBridge), [`MemorySystemEnv`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=MemorySystemEnv), and parsers. Links no OS libraries. |
| `native` | Links the Apple (AppKit/UIKit), Win32, and Linux (GIO Portal / fallback) OS cores and exposes `native::NativeSystemEnv`. Enable in host binaries only. |

## Platform Summary

- **Apple**: AppKit / UIKit (`AppleSystemEnvHost`, `NativeSystemEnv`).
- **Android**: `Configuration`, `UiModeManager`, `DisplayMetrics`, `DateFormat` (`AndroidSystemEnvHost`).
- **Web**: `matchMedia`, `devicePixelRatio`, font probe, `navigator.language`, `Intl` (`nativeview-system-env-web`).
- **Windows**: Registry Personalize/Accessibility, `SystemParametersInfoW`, DWM, `GetDpiForWindow` (`NativeSystemEnv`, `windows/Core.cpp`).
- **Linux**: XDG Desktop Portal (`gio-2.0`) or env/`settings.ini` fallback, plus GTK4 and Qt6 hosts.
- **Tests**: deterministic in-memory [`MemorySystemEnv`](https://docs.rs/nativeview-system-env/latest/nativeview_system_env/?search=MemorySystemEnv).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
