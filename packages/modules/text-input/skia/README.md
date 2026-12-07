<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-text-input-skia`

[![crates.io](https://img.shields.io/crates/v/nativeview-text-input-skia.svg)](https://crates.io/crates/nativeview-text-input-skia)
[![docs.rs](https://docs.rs/nativeview-text-input-skia/badge.svg)](https://docs.rs/nativeview-text-input-skia)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-text-input-skia) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/text-input/skia)

Skia [`SkiaTableSystem`](https://docs.rs/nativeview-text-input-skia/latest/nativeview_text_input_skia/?search=SkiaTableSystem) + [`SkiaEditHandler`](https://docs.rs/nativeview-text-input-skia/latest/nativeview_text_input_skia/?search=SkiaEditHandler) leaf adapter for `nv.text_input`
([`TextInputSkiaSystem`](https://docs.rs/nativeview-text-input-skia/latest/nativeview_text_input_skia/?search=TextInputSkiaSystem)).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/module-text-input-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/module-text-input-light.svg">
  <img alt="nativeview-text-input Editing, IME, and Password Masking" src="https://nativeview.org/assets/docs/module-text-input-light.svg">
</picture>

Registering [`TextInputSkiaSystem::new`](https://docs.rs/nativeview-text-input-skia/latest/nativeview_text_input_skia/?search=TextInputSkiaSystem%3A%3Anew) onto a [`SkiaBackend`](https://docs.rs/nativeview-backend-skia/latest/nativeview_backend_skia/?search=SkiaBackend)
wires both direct-paint rendering (focus ring, selection highlights, placeholder, password
bullet masking, multiline text, IME preedit underline, device-pixel-snapped caret) and
interactive UAX #29 editing, BiDi caret navigation, clipboard copy/cut/paste, pointer
multi-click/drag selection, IME composition, and AccessKit editing.

## Quick Start

```rust
use nativeview_text_input_skia::edit::{delete_backward, insert_text_at};
use nativeview_text_input_skia::TextInputSkiaSystem;

let system = TextInputSkiaSystem::new();
assert!(system.focus_state().focused_node.is_none());

let (text, caret) = insert_text_at("hello", 5, None, " world");
assert_eq!((text.as_str(), caret), ("hello world", 11));

let (trimmed, caret) = delete_backward(&text, caret, None).expect("non-empty");
assert_eq!((trimmed.as_str(), caret), ("hello worl", 10));
```

## Feature Flags

| Feature | Default | Description |
| :--- | :---: | :--- |
| `skia-metal` | No | Forwards Metal GPU support to `nativeview-backend-skia` (Apple targets) |
| `skia-vulkan` | No | Forwards Vulkan GPU support to `nativeview-backend-skia` |
| `skia-d3d` | No | Forwards Direct3D 12 GPU support to `nativeview-backend-skia` (Windows targets) |

## Key Modules & Types

- [`TextInputSkiaSystem`](https://docs.rs/nativeview-text-input-skia/latest/nativeview_text_input_skia/?search=TextInputSkiaSystem) — `SkiaTableSystem` + `SkiaEditHandler` plugin with shared focus/IME state.
- [`edit`](https://docs.rs/nativeview-text-input-skia/latest/nativeview_text_input_skia/?search=edit) — Pure UAX #29 grapheme editing, paste sanitization, and W3C key classification.
- [`geometry`](https://docs.rs/nativeview-text-input-skia/latest/nativeview_text_input_skia/?search=geometry) — Inner-rect inset math, BiDi hit-testing, horizontal scrolling, selection rects, and caret snapping.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
