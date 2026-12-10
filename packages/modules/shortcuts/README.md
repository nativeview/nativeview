<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-shortcuts`

[![crates.io](https://img.shields.io/crates/v/nativeview-shortcuts.svg)](https://crates.io/crates/nativeview-shortcuts)
[![docs.rs](https://docs.rs/nativeview-shortcuts/badge.svg)](https://docs.rs/nativeview-shortcuts)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/shortcuts) · [API Reference](https://docs.rs/nativeview-shortcuts) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/shortcuts)

Declarative, priority-scoped keyboard shortcuts for
[Native View Engine](https://docs.rs/nativeview).

`nativeview-shortcuts` provides a priority-scoped [`ShortcutRegistry`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutRegistry), cross-platform primary
modifier mapping (`⌘` on Apple platforms, `Ctrl` on Windows/Linux/Android), layout-independent
physical keys, text-input and IME composition guards, and [`ActiveShortcuts`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ActiveShortcuts) for synchronous
`preventDefault()` checks across native and web hosts.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-shortcuts-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-shortcuts-light.svg">
  <img alt="nativeview-shortcuts Scoped Keyboard Chords" src="https://nativeview.org/assets/docs/module-shortcuts-light.svg">
</picture>

## Quick Start

Register scoped shortcuts, format platform-appropriate hints (`⌘K` vs `Ctrl+K`), and resolve
key events:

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

- [`ShortcutRegistry`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutRegistry), [`ShortcutSpec`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutSpec), [`KeyTrigger`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=KeyTrigger), and [`ShortcutInput`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutInput) — priority-scoped
  shortcut registry with modal barriers, text-input filtering, and IME suppression.
- [`keys`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=keys) ([`ModFlags`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ModFlags), [`PhysicalKeyCode`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=PhysicalKeyCode), [`NamedShortcutKey`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=NamedShortcutKey), [`PlatformKeyStyle`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=PlatformKeyStyle)) —
  portable W3C key and modifier vocabulary.
- [`Shortcuts`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=Shortcuts) (`nv.shortcuts`), [`ShortcutBindings`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ShortcutBindings), and [`ActiveShortcuts`](https://docs.rs/nativeview-shortcuts/latest/nativeview_shortcuts/?search=ActiveShortcuts) — store table,
  resource, and incremental cache for synchronous host `preventDefault()` checks.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
