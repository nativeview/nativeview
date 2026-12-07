<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-shortcuts`

[![crates.io](https://img.shields.io/crates/v/nativeview-shortcuts.svg)](https://crates.io/crates/nativeview-shortcuts)
[![docs.rs](https://docs.rs/nativeview-shortcuts/badge.svg)](https://docs.rs/nativeview-shortcuts)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-shortcuts) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/shortcuts)

Declarative, priority-scoped keyboard shortcuts (`nv.shortcuts`) for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-shortcuts` provides a sparse 1-word [`Shortcuts`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=Shortcuts) table attached only to root
shortcut providers (`0 B` on all other nodes), a flat [`ShortcutBindings`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutBindings) word-buffer resource,
a zero-allocation priority-scoped [`ShortcutRegistry`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutRegistry), and [`ActiveShortcuts`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ActiveShortcuts) for synchronous
`preventDefault()` checks across native desktop and web hosts.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-shortcuts-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-shortcuts-light.svg">
  <img alt="nativeview-shortcuts Scoped Keyboard Chords" src="https://nativeview.org/assets/docs/module-shortcuts-light.svg">
</picture>

## Quick Start

Register scoped shortcuts, format platform-idiomatic hints (`⌘K` vs `Ctrl+K`), and resolve key
events with zero allocations:

```rust
use nativeview_shortcuts::{
    ModFlags, PhysicalKeyCode, PlatformKeyStyle, ShortcutInput, ShortcutRegistry, ShortcutSpec,
};

let mut reg = ShortcutRegistry::new();
let global = reg.push_scope(0, true, false);
let cmd_k = ShortcutSpec::physical(ModFlags::PRIMARY, PhysicalKeyCode::KeyK)
    .allow_in_text_input();
let id = reg.register(global, cmd_k);

let mut hint = String::new();
cmd_k.format_into(PlatformKeyStyle::Apple, &mut hint);
assert_eq!(hint, "⌘K");

let input = ShortcutInput {
    key: "k",
    code: "KeyK",
    meta: true,
    in_text_input: true,
    ..ShortcutInput::default()
};
assert_eq!(reg.resolve(&input, PlatformKeyStyle::Apple), Some(id));
```

## Feature Flags

| Feature | Enables |
| :--- | :--- |
| `runtime` | `runtime_interceptor::ShortcutsRuntimeInterceptor` and `install_shortcuts_runtime` for `SurfaceRuntime`. |

## Key Types & Modules

- [`Shortcuts`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=Shortcuts) (`nv.shortcuts`) & [`ShortcutBindings`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutBindings) — sparse table and flat resource
  publishing active [`PackedShortcutRule`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=PackedShortcutRule)s to hosts.
- [`ShortcutRegistry`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutRegistry), [`ShortcutSpec`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutSpec), [`KeyTrigger`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=KeyTrigger), & [`ShortcutInput`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutInput) — priority-scoped
  binding registry with IME-safe, zero-allocation resolution.
- [`keys`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=keys) ([`ModFlags`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ModFlags), [`PhysicalKeyCode`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=PhysicalKeyCode), [`NamedShortcutKey`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=NamedShortcutKey), [`PlatformKeyStyle`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=PlatformKeyStyle)) —
  portable W3C key/modifier vocabulary.
- [`ActiveShortcuts`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ActiveShortcuts) — incremental store-synced cache for synchronous `preventDefault()`.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
